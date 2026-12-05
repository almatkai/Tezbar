# Windows native performance and package size

Measured on 5 December 2026 with the beta.16 Windows x64 release configuration. The baseline is `e66e0f9`, the fetched `origin/main`. The final executable and installer use clean commit `e1aa14e`. The subsequent test and measurement-probe commit `1d750bf` adds coverage for live sessions and canceled installs. The embedded metadata, full hashes and individual measurements are in the [measurement receipt](windows-idle-latency-size.json).

After closing the last Raycast extension and hiding the launcher for 60 seconds, process-tree private commit fell from 207.42 to 43.05 MB (4.82×). A fresh production process used 42.58 and 42.73 MB of private commit. Cold production activation to a visible launcher improved by 1.84×. Built-in launcher UI queries took 4.4% longer at p50 and 1.0% longer at p95. First Raycast use took 10.5% longer in this sample. The vector-only Deep Search p95 improved by 26.8%. Installer size fell 9.3% and installed size fell 18.9%. The 5× general latency and 4× size goals remain unmet.

## Windows results

| Metric | Baseline | Final | Change |
|---|---:|---:|---:|
| Idle, production entry point · Working set | 57.31 MB | 57.85 MB | +0.9% |
| Idle, production entry point · Private committed | 42.58 MB | 42.73 MB | +0.4% |
| Idle, production entry point · Private working set | 14.30 MB | 14.48 MB | +1.2% |
| Idle, production entry point · Estimated PSS | 20.44 MB | 20.67 MB | +1.1% |
| After extension disposal and 60 s hidden · Process tree private committed | 207.42 MB | 43.05 MB | -79.2% |
| After extension disposal and 60 s hidden · Process tree summed working set | 78.23 MB | 11.29 MB | -85.6% |
| Idle, isolated preview · Working set | 39.96 MB | 40.30 MB | +0.9% |
| Idle, isolated preview · Private committed | 39.07 MB | 39.03 MB | -0.1% |
| Idle, isolated preview · Private working set | 11.03 MB | 11.02 MB | -0.2% |
| Idle, isolated preview · Estimated PSS | 15.16 MB | 15.20 MB | +0.2% |
| Cold production start and activation to visible launcher | 964.6 ms | 524.7 ms | -45.6% |
| Cold production start and activation to paint flush | 1,200.5 ms | 828.7 ms | -31.0% |
| Fresh preview process to visible launcher window | 298.8 ms | 301.9 ms | +1.1% |
| Fresh preview process to synchronous paint and DWM flush | 459.9 ms | 470.0 ms | +2.2% |
| Fresh preview process to accessible launcher search field | 623.8 ms | 625.9 ms | +0.3% |
| Resident production activation to visible launcher | 440.5 ms | 183.4 ms | -58.4% |
| Resident production activation to paint flush | 604.4 ms | 337.1 ms | -44.2% |
| Resident preview activation to visible window | 41.3 ms | 38.7 ms | -6.2% |
| Resident preview activation to paint flush | 188.7 ms | 178.8 ms | -5.3% |
| Production installation verification | 397.9 ms | 178.6 ms | -55.1% |
| Built-in launcher queries p50 | 57.7 ms | 60.3 ms | +4.4% |
| Built-in launcher queries p95 | 63.5 ms | 64.1 ms | +1.0% |
| Deep Search body-text queries p50 | 84.2 ms | 77.9 ms | -7.5% |
| Deep Search body-text queries p95 | 93.4 ms | 104.6 ms | +12.0% |
| Deep Search vector-only queries p50 | 73.0 ms | 61.1 ms | -16.4% |
| Deep Search vector-only queries p95 | 102.4 ms | 74.9 ms | -26.8% |
| Open Settings to visible window | 30.6 ms | 31.5 ms | +2.9% |
| Open Settings to accessible category list | 149.6 ms | 120.1 ms | -19.7% |
| First Raycast extension execution to accessible list | 1,037.0 ms | 1,146.4 ms | +10.5% |
| Windows executable | 71.26 MB | 65.42 MB | -8.2% |
| Windows NSIS installer | 21.03 MB | 19.07 MB | -9.3% |
| Windows installed files | 96.60 MB | 78.37 MB | -18.9% |

Timings are medians unless marked p95. UI command and Deep Search timings pool 40 and 24 measured queries per build, respectively. Each build had four process starts for the visible/paint measurement, two for the accessible search field, two for each 60-second idle mode, two for extension/settings first use and six for admission. The Windows desktop was locked. DXGI event tracing required privileges unavailable to this session, the GPU display-source counter stayed zero and a window capture returned black pixels. The paint-flush and accessible-content measurements are the observed startup milestones. The first displayed nonblank frame remains unverified.

The production idle cohort ran the ordinary no-argument executable with temporary Windows home, data, cache, temp and config directories, onboarding complete, clipboard watching disabled and a child-process loopback proxy. The fresh production and isolated preview processes both remained hidden for the full 60 seconds. All production profiles contained initialized version-1 native UI preferences. UI Automation confirmed the home search field when a second no-argument process activated the owner. A preliminary fixture omitted the preferences file and opened migration recovery. Its timings are excluded. The production cohort includes the tray and ordinary background services. For cold production activation, the clock started before creating the owner process. Once its private instance was claimed and its log file appeared, a second ordinary launch requested activation. Both launches underwent production admission. The visible and paint-flush metrics cover this entire sequence. A separate UI Automation check confirmed the launcher search field for all eight trials.

Sizes use decimal MB. Installed size is the sum of regular file lengths from the extracted NSIS installation, including its generated uninstaller. It excludes installer-only plugins, filesystem allocation rounding and user data. I checked every extracted application file against the staged bytes and ran the installed executable's `--verify-installation` on both trees. The packages use the release resource planner, NSIS template, production file hashes and reviewed offline NSIS 3.11 kit. A minimal NSIS package using the same LZMA settings and only the final native executable measured 14,762,225 bytes. A separate esbuild-only package measured 3,737,747 bytes. The native executable alone exceeds the 5 MB target under these settings. A private product identifier and an unsigned test installer allowed measurement without the unavailable updater signing key.

## What occupied memory

Before editing, the first 60-second hidden launch used 55,189,504 bytes of working set, 39,120,896 private committed bytes, 11,096,064 private resident bytes and an estimated 17,390,445 proportional resident bytes. The largest mapped image was Tezbar itself at 23,842,816 resident bytes. Private virtual regions accounted for 8,994,816 resident bytes. The Intel compiler and D3D driver images accounted for 1,867,776 and 1,560,576 bytes respectively. DirectWrite accounted for 884,736 bytes. Which executable pages stayed resident varied substantially with Windows file caching.

In the matched preview idle runs, 13 thread stacks occupied 262,144–286,720 resident bytes in total. The GPU process counters reported 8,257,536–8,294,400 bytes of shared GPU memory and zero dedicated bytes. CPU time over seconds 55–60 was 0.0, 0.0, 31.25, 0.0 ms across four observations. Private commit was about 39.0 MB. These counters account for stacks, mapped images and GPU allocations separately. Heap arena ownership, individual texture atlases and font atlas allocations were unresolved.

At startup the native app creates a hidden 760 × 640 GPUI launcher window and its D3D rendering resources. The application owner uses that window handle for activation, migration, settings routing and viewport notifications. The launcher database was present on disk. The knowledge database had never opened, and there was no Bun, Node or embedding process. The knowledge idle handler already guards its SQLite shrink behind a check for an initialized store. A used knowledge connection stays open, and the separate packed semantic cache has a 120-second idle expiry. In the ordinary production cohort both builds also had no idle JS or embedding process. The Windows package inventory contains no bundled Gemma runtime. No model was downloaded for this test.

### Idle after an extension

Each run opened the installed Raycast SDK fixture and verified its list items. Escape disposed the view and returned to the native launcher search field. The ordinary close-to-hide handler then ran and the app was left untouched for 60 seconds. Both baseline runs retained two Bun processes, a console host and esbuild. Both final runs had zero descendants. The process-tree rows above include the native app and every live descendant. Summing working sets can count shared pages more than once. Private commit measures the total private allocation across these processes. An open extension or active install still holds the worker. A later explicit extension run starts a fresh worker after retirement.

### Idle after a search

A separate cohort searched the 1,200-document vector-only fixture through Deep Search, verified the three expected result groups across five rounds, requested a normal close-to-hide and waited 60 seconds. The existing Windows working-set trim runs on this path. Both builds then showed the launcher again.

| Metric | Baseline | Final | Change |
|---|---:|---:|---:|
| Working set | 13.28 MB | 13.80 MB | +3.9% |
| Private committed | 40.25 MB | 40.33 MB | +0.2% |
| Private working set | 6.76 MB | 6.82 MB | +0.9% |
| Estimated PSS | 7.69 MB | 7.82 MB | +1.6% |
| Reactivate to visible launcher | 38.4 ms | 33.9 ms | -11.8% |

## Changes and controlled measurements

| Commit | Change | Measurement |
|---|---|---|
| `3d6cc1b` | Index successful launcher history by query, descending timestamp and action ID | The bundled SQLite 3.46 query plan eliminated its temporary sort. Existing databases build the new index once on upgrade. The top 20 IDs stayed identical. With 4,000 successful actions for one query, median lookup fell from 9.39 to 0.141 ms. With 64 actions it fell from 0.298 to 0.132 ms. Five prior actions took 0.102 to 0.077 ms. |
| `42ae003` | Reuse a byte matcher for the embedded provenance marker | On the same 71,257,088-byte baseline executable, the scalar scan took 150.76 ms and the new scan took 11.41 ms. Eight alternating observations per implementation found the same marker count. Production installation verification also hashes every declared resource. |
| `107d0ec` | Ship one esbuild toolchain, co-located with the worker | With the baseline executable held constant, staged payload fell from 96,470,938 to 84,683,540 bytes. NSIS already compresses duplicate blocks, so this reduced the default-dictionary installer by only 10,313 bytes. The remaining esbuild executable is 11,635,200 bytes. |
| `79d14a1` | Use Cargo size optimization for the native application crate | PE code occupied 51,762,176 bytes at baseline and 46,450,176 in the final build. Read-only data fell from 16,476,160 to 16,036,864. This executable comparison includes the other Rust changes. The app's search, SQLite and renderer dependencies keep their existing release optimization. |
| `214c22c` | Enable the existing joined FTS5 BM25 implementation for the qualified Windows launcher | The optimized x64 MSVC oracle verified exact scores, ties and full ordered JSON, including after stats changes, rollback and reopening. The SQLite version gate remains in force. See the seven input cases below. |
| `38a644f` | Ask both live launcher database threads to shrink their SQLite caches on the existing idle event | After searching a 10,400-document database, SQLite reported 2,102,664 cached bytes on the measured connection. The shrink reduced it to 5,000. The hide timer fires after five seconds. This demonstrates recoverable cache after use. A fresh, never-opened launcher has a different idle workload. |
| `5a92021` | Increase the NSIS LZMA dictionary to 32 MiB | Same baseline executable and deduplicated resource payload, 21,021,423 to 19,811,597 installer bytes. The installer needs more temporary decompression memory. |
| `36e7fe1` | Omit the macOS worker icon on Windows and retire obsolete files after copying their replacements | Same executable and dictionary, 19,811,597 to 19,362,608 installer bytes. A compiled NSIS probe exercised the rendered copy and cleanup commands in three isolated directories. It removed old payload files only in the registered previous install with its existing manifest and preserved an unrelated file inside the old tree. |
| `e1aa14e` | Stop the Bun worker once the final session, pending replies and active host operations have finished, with two seconds of reuse grace | The post-extension cohort above measured the complete process tree. The real SDK demand test held a live session past the grace period, refreshed it, disposed it, and started a fresh worker for a later command. A separate Tokio probe checked arrivals during grace and cancellation of an in-flight install. |

## Launcher query details

| Input over 10,400 indexed documents | Baseline p50 / p95 (ms) | Final p50 / p95 (ms) |
|---|---:|---:|
| Home (empty query) | 7.48 / 8.98 | 7.57 / 8.02 |
| `Calculator 10001` | 6.14 / 6.68 | 5.96 / 6.91 |
| `calc` | 6.32 / 8.12 | 5.75 / 6.39 |
| `calclator` | 9.89 / 15.25 | 9.57 / 10.35 |
| `сфдсгдфещк` | 6.20 / 8.71 | 6.57 / 7.08 |
| `document` | 17.59 / 24.23 | 11.49 / 12.17 |
| `zzzxxyyqq` | 4.37 / 6.27 | 4.37 / 6.18 |

The Rust harness called the production database search with a fixed clock, 10,000 indexed file documents and 400 application documents. Each process warmed each query three times, then timed 40 returns. The table uses the average of the two run-level quantiles per build. The complete returned arrays, including actions, order and scores, matched baseline for every input. The broad `document` query fell from 17.59 to 11.49 ms at p50. Its 1.53× speedup applies to the database call on the seeded corpus. For history isolation, the bundled SQLite harness ran the production query against the same seeded database with and without the new index in baseline/final/final/baseline order. Each cell summarized 100 timed calls after ten warm-ups.

## Measurement conditions and verification

- Windows 10 Home build 19045, Intel Core i5-10300H, integrated Intel graphics, 16 GB RAM. Both native builds used local `cargo +1.98.1 build --release --locked --offline -j2 -p tezbar-native --bin tezbar --target x86_64-pc-windows-msvc`. No application build ran on CI. The GPU and filesystem caches were left in their normal state between fresh processes.
- The initial baseline preceded all source edits. Competing local compilation inflated the first three fresh-process paint-flush times to 13.61, 8.49 and 10.64 seconds. The comparison table uses the retained baseline and final executable in alternating ABBA order after the builds and quality gates finished. Tests used fresh marked temporary profiles with onboarding completed and desktop integrations disabled. The preview goes through the ordinary GPUI and core code. Production provenance admission was timed separately.
- The original launcher UI timing was 72.7 ms p50 and 182 ms p95. As system load changed, the follow-up baseline also changed. The paired cohort supplies both columns for every speed comparison.
- The 60-second idle sample involved no window interaction. Windows supplied working set and private commit through `GetProcessMemoryInfo`. The resident-page probe used `QueryWorkingSet` for private WS and estimated PSS, dividing each shared 4 KiB page by Windows' reported share count, capped at seven. The GPU process memory counter is reported separately. Region and thread-stack attribution used `VirtualQueryEx` and each thread's stack range.
- UI Automation confirmed a result specific to each completed query and the expected command for clipboard, snippets, vault, disk and settings. One five-query warm-up preceded four timed rounds per process. Opening Settings required a second window and visible General and Knowledge categories. The Raycast fixture was installed in the temporary profile. Selecting Fixture List started its JS worker, compiled the TSX and returned an accessible list of items. Timings include the cost of observing the UI.
- Deep Search used 1,200 indexed local documents across three groups. The body-text workload placed each query in the contents only. A separate vector-only workload put the query in neither filename nor contents and used deterministic 384-dimensional built-in embeddings. Each of three queries had to return the matching filename group at the top. Both exercised the built application. Learned Gemma inference and macOS package size remain unmeasured under the Windows-only build constraint.
- The Cargo size setting also applies when the native application crate is compiled on macOS. This branch has no macOS executable, signing verification or measured Mac size delta.
- `pnpm typecheck` passed. `pnpm test` passed on the repository's Node 22.13.0 with 750 passing and three skipped. The 16 native release-tool tests passed. Two startup-demand cases ran against the release core, including a real Bun session held open past the grace period. The request-cancellation and idle-timer probes passed. The optimized Rust ranking oracle and both extracted installations' admission checks passed. The release launcher, settings, Deep Search and Raycast extension were exercised through their native windows.

To repeat the launcher and Settings measurement on a locally extracted build, pass its directory to the [PowerShell probe](windows-launcher-probe.ps1). The optional idle mode first leaves the process hidden for 60 seconds and measures activation by a second instance. With `-ExtensionIdle`, the probe installs the repository fixture into its temporary profile, opens and disposes its list, hides the launcher, then reports the app and its complete descendant process tree after 60 seconds. This mode requires a locally available Bun runtime. The probe returns the temporary profile path with the samples.

```powershell
.\docs\performance\windows-launcher-probe.ps1 -InstallDirectory C:\bench\tezbar
.\docs\performance\windows-launcher-probe.ps1 -InstallDirectory C:\bench\tezbar -Idle
.\docs\performance\windows-launcher-probe.ps1 -InstallDirectory C:\bench\tezbar -ExtensionIdle
```
