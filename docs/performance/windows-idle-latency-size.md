# Windows native performance and package size

Measured on 5 December 2026 with the beta.16 Windows x64 release configuration. The baseline is `e66e0f9`, the fetched `origin/main`. The final executable embeds clean commit `38a644f`. The two later packaging commits, through `36e7fe1`, produced the final installer. The embedded metadata, full hashes and individual measurements are in the [measurement receipt](windows-idle-latency-size.json).

The Windows installer shrank 9.4% and the installed files shrank 18.8%. Production verification improved from 396 to 169 ms. The history lookup with 4,000 previous successful actions sped up by 67×, and the broad full-text launcher query by 1.49×. Idle memory, overall responsiveness and installer size all missed the requested multiples. The first extension execution was 4% slower in this cohort, and the Deep Search body-text median rose from 77 to 90 ms. The 40-query launcher UI sample showed a lower median and a nearly unchanged p95.

## Windows results

| Metric | Baseline | Final | Change |
|---|---:|---:|---:|
| Idle, production entry point · Working set | 57.60 MB | 57.82 MB | +0.4% |
| Idle, production entry point · Private committed | 42.86 MB | 42.77 MB | -0.2% |
| Idle, production entry point · Private working set | 14.59 MB | 14.47 MB | -0.8% |
| Idle, production entry point · Estimated PSS | 20.73 MB | 20.66 MB | -0.3% |
| Idle, isolated preview · Working set | 39.92 MB | 40.26 MB | +0.9% |
| Idle, isolated preview · Private committed | 39.06 MB | 39.05 MB | 0.0% |
| Idle, isolated preview · Private working set | 11.01 MB | 11.01 MB | 0.0% |
| Idle, isolated preview · Estimated PSS | 15.14 MB | 15.18 MB | +0.3% |
| Cold production start and activation to visible launcher | 840.8 ms | 483.1 ms | -42.5% |
| Cold production start and activation to paint flush | 1072.5 ms | 755.0 ms | -29.6% |
| Fresh preview process to visible launcher window | 455.3 ms | 327.2 ms | -28.1% |
| Fresh preview process to synchronous paint and DWM flush | 680.3 ms | 543.3 ms | -20.1% |
| Fresh preview process to accessible launcher search field | 678.9 ms | 674.9 ms | -0.6% |
| Resident production activation to visible launcher | 438.4 ms | 188.4 ms | -57.0% |
| Resident production activation to paint flush | 594.0 ms | 340.0 ms | -42.8% |
| Resident preview activation to visible window | 39.0 ms | 42.7 ms | +9.4% |
| Resident preview activation to paint flush | 193.3 ms | 192.5 ms | -0.4% |
| Production installation verification | 395.6 ms | 169.1 ms | -57.3% |
| Built-in launcher queries p50 | 46.0 ms | 33.8 ms | -26.5% |
| Built-in launcher queries p95 | 62.6 ms | 64.0 ms | +2.1% |
| Deep Search body-text queries p50 | 76.5 ms | 89.8 ms | +17.3% |
| Deep Search body-text queries p95 | 107.0 ms | 94.3 ms | -11.8% |
| Deep Search vector-only queries p50 | 65.7 ms | 59.9 ms | -8.8% |
| Deep Search vector-only queries p95 | 76.6 ms | 75.8 ms | -1.0% |
| Open Settings to visible window | 38.0 ms | 35.0 ms | -8.1% |
| Open Settings to accessible category list | 134.1 ms | 130.4 ms | -2.7% |
| First Raycast extension execution to accessible list | 1,097.7 ms | 1,143.3 ms | +4.2% |
| Windows executable | 71.26 MB | 65.45 MB | -8.2% |
| Windows NSIS installer | 21.03 MB | 19.05 MB | -9.4% |
| Windows installed files | 96.60 MB | 78.39 MB | -18.8% |

Timings are medians unless marked p95. UI command and Deep Search timings pool 40 and 24 measured queries per build, respectively. Each build had four process starts for the visible/paint measurement, two for the accessible search field, two for each 60-second idle mode, two for extension/settings first use and six for admission. The Windows desktop was locked. DXGI event tracing required privileges unavailable to this session, the GPU display-source counter stayed zero and a window capture returned black pixels. The paint-flush and accessible-content measurements are the observed startup milestones. The first displayed nonblank frame remains unverified.

The production idle cohort ran the ordinary no-argument executable with temporary Windows home, data, cache, temp and config directories, onboarding complete, clipboard watching disabled and a child-process loopback proxy. Both 60-second idle cohorts were hidden. All production profiles contained initialized version-1 native UI preferences. UI Automation confirmed the home search field when a second no-argument process activated the owner. A preliminary fixture omitted the preferences file and opened migration recovery. Its timings are excluded. The production cohort includes the tray and ordinary background services. For cold production activation, the clock started before creating the owner process. Once its private instance was claimed and its log file appeared, a second ordinary launch requested activation. Both launches underwent production admission. The visible and paint-flush metrics cover this entire sequence. A separate UI Automation check confirmed the launcher search field for all eight trials.

Sizes use decimal MB. Installed size is the sum of regular file lengths from the extracted NSIS installation, including its generated uninstaller. It excludes installer-only plugins, filesystem allocation rounding and user data. I checked every extracted application file against the staged bytes and ran the installed executable's `--verify-installation` on both trees. The packages use the release resource planner, NSIS template, production file hashes and reviewed offline NSIS 3.11 kit. A minimal NSIS package using the same LZMA settings and only the final native executable measured 14,784,983 bytes. A separate esbuild-only package measured 3,737,747 bytes. The native executable alone exceeds the 5 MB target under these settings. A private product identifier and an unsigned test installer allowed measurement without the unavailable updater signing key.

## What occupied memory

Before editing, the first 60-second hidden launch used 55,189,504 bytes of working set, 39,120,896 private committed bytes, 11,096,064 private resident bytes and an estimated 17,390,445 proportional resident bytes. The largest mapped image was Tezbar itself at 23,842,816 resident bytes. Private virtual regions accounted for 8,994,816 resident bytes. The Intel compiler and D3D driver images accounted for 1,867,776 and 1,560,576 bytes respectively. DirectWrite accounted for 884,736 bytes. Which executable pages stayed resident varied substantially with Windows file caching.

In the matched preview idle runs, the 13 thread stacks occupied 266,240–278,528 resident bytes in total. The GPU process counters reported 8,220,672–8,290,304 bytes of shared GPU memory and zero dedicated bytes. Three of four observations added no measurable CPU time over seconds 55–60. The fourth added one 15.62 ms tick. Private committed memory remained about 39.1 MB. These counters account for stacks, mapped images and GPU allocations separately. Heap arena ownership, individual texture atlases and font atlas allocations were unresolved.

The hidden process already creates the GPUI window, a D3D device and its rendering resources. The launcher database was present on disk. The knowledge database had never opened, and there was no Bun, Node or embedding process. The knowledge idle handler already guards its SQLite shrink behind a check for an initialized store. A used knowledge connection stays open, and the separate packed semantic cache has a 120-second idle expiry. In the ordinary production cohort both builds also had no idle JS or embedding process. The Windows package inventory contains no bundled Gemma runtime. No model was downloaded for this test.

### Idle after a search

A third cohort searched the 1,200-document vector-only fixture through Deep Search, verified the three expected result groups across five rounds, requested a normal close-to-hide and waited 60 seconds. The existing Windows working-set trim runs on this path. Both builds then showed the launcher again.

| Metric | Baseline | Final | Change |
|---|---:|---:|---:|
| Working set | 13.37 MB | 13.65 MB | +2.1% |
| Private committed | 41.18 MB | 40.34 MB | -2.0% |
| Private working set | 6.76 MB | 6.82 MB | +0.8% |
| Estimated PSS | 7.70 MB | 7.79 MB | +1.2% |
| Reactivate to visible launcher | 35.8 ms | 36.4 ms | +1.6% |

## Changes and controlled measurements

| Commit | Change | Measurement |
|---|---|---|
| `3d6cc1b` | Index successful launcher history by query, descending timestamp and action ID | The bundled SQLite 3.46 query plan eliminated its temporary sort. The top 20 IDs stayed identical. With 4,000 successful actions for one query, median lookup fell from 9.39 to 0.141 ms. With 64 actions it fell from 0.298 to 0.132 ms. Five prior actions took 0.102 to 0.077 ms. |
| `42ae003` | Reuse a byte matcher for the embedded provenance marker | On the same 71,257,088-byte baseline executable, the scalar scan took 150.76 ms and the new scan took 11.41 ms. Eight alternating observations per implementation found the same marker count. Production installation verification also hashes every declared resource. |
| `107d0ec` | Ship one esbuild toolchain, co-located with the worker | With the baseline executable held constant, staged payload fell from 96,470,938 to 84,683,540 bytes. NSIS already compresses duplicate blocks, so this reduced the default-dictionary installer by only 10,313 bytes. The remaining esbuild executable is 11,635,200 bytes. |
| `79d14a1` | Use Cargo size optimization for the native application crate | PE code occupied 51,762,176 bytes at baseline and 46,489,088 in the final build. Read-only data fell from 16,476,160 to 16,022,528. This executable comparison includes the other Rust changes. The app's search, SQLite and renderer dependencies keep their existing release optimization. |
| `214c22c` | Enable the existing joined FTS5 BM25 implementation for the qualified Windows launcher | The optimized x64 MSVC oracle verified exact scores, ties and full ordered JSON, including after stats changes, rollback and reopening. The SQLite version gate remains in force. See the seven input cases below. |
| `38a644f` | Ask both live launcher database threads to shrink their SQLite caches on the existing idle event | After searching a 10,400-document database, SQLite reported 2,102,664 cached bytes on the measured connection. The shrink reduced it to 5,000. The hide timer fires after five seconds. This demonstrates recoverable cache after use. A fresh, never-opened launcher has a different idle workload. |
| `5a92021` | Increase the NSIS LZMA dictionary to 32 MiB | Same baseline executable and deduplicated resource payload, 21,021,423 to 19,811,597 installer bytes. The installer needs more temporary decompression memory. |
| `36e7fe1` | Omit the macOS worker icon on Windows and retire obsolete files after copying their replacements | Same executable and dictionary, 19,811,597 to 19,362,608 installer bytes. A compiled NSIS probe exercised the rendered copy and cleanup commands in three isolated directories. It removed old payload files only in the registered previous install with its existing manifest and preserved an unrelated file inside the old tree. |

## Launcher query details

| Input over 10,400 indexed documents | Baseline p50 / p95 (ms) | Final p50 / p95 (ms) |
|---|---:|---:|
| Home (empty query) | 7.53 / 7.77 | 7.45 / 8.80 |
| `Calculator 10001` | 6.07 / 6.32 | 5.83 / 6.04 |
| `calc` | 5.89 / 6.57 | 5.56 / 5.80 |
| `calclator` | 9.05 / 9.70 | 9.51 / 11.76 |
| `сфдсгдфещк` | 6.09 / 7.52 | 6.62 / 7.64 |
| `document` | 17.32 / 19.10 | 11.62 / 12.03 |
| `zzzxxyyqq` | 4.31 / 4.45 | 4.38 / 5.33 |

The Rust harness called the production database search with a fixed clock, 10,000 indexed file documents and 400 application documents. Each process warmed each query three times, then timed 40 returns. The table uses the average of the two run-level quantiles per build. The complete returned arrays, including actions, order and scores, matched baseline for every input. For history isolation, the bundled SQLite harness ran the production query against the same seeded database with and without the new index in baseline/final/final/baseline order. Each cell summarized 100 timed calls after ten warm-ups.

## Measurement conditions and verification

- Windows 10 Home build 19045, Intel Core i5-10300H, integrated Intel graphics, 16 GB RAM. Both native builds used local `cargo +1.98.1 build --release --locked --offline -j2 -p tezbar-native --bin tezbar --target x86_64-pc-windows-msvc`. No application build ran on CI. The GPU and filesystem caches were left in their normal state between fresh processes.
- The initial baseline preceded all source edits. Competing local compilation inflated the first three fresh-process paint-flush times to 13.61, 8.49 and 10.64 seconds. The comparison table uses the retained baseline and final executable in alternating ABBA order after the builds and quality gates finished. Tests used fresh marked temporary profiles with onboarding completed and desktop integrations disabled. The preview goes through the ordinary GPUI and core code. Production provenance admission was timed separately.
- The original launcher UI timing was 72.7 ms p50 and 182 ms p95. As system load changed, the follow-up baseline also changed. The paired cohort supplies both columns for every speed comparison.
- The 60-second idle sample involved no window interaction. Windows supplied working set and private commit through `GetProcessMemoryInfo`. The resident-page probe used `QueryWorkingSet` for private WS and estimated PSS, dividing each shared 4 KiB page by Windows' reported share count, capped at seven. The GPU process memory counter is reported separately. Region and thread-stack attribution used `VirtualQueryEx` and each thread's stack range.
- UI Automation confirmed a result specific to each completed query and the expected command for clipboard, snippets, vault, disk and settings. One five-query warm-up preceded four timed rounds per process. Opening Settings required a second window and visible General and Knowledge categories. The Raycast fixture was installed in the temporary profile. Selecting Fixture List started its JS worker, compiled the TSX and returned an accessible list of items. Timings include the cost of observing the UI.
- Deep Search used 1,200 indexed local documents across three groups. The body-text workload placed each query in the contents only. A separate vector-only workload put the query in neither filename nor contents and used deterministic 384-dimensional built-in embeddings. Each of three queries had to return the matching filename group at the top. Both exercised the built application. Learned Gemma inference and macOS package size remain unmeasured under the Windows-only build constraint.
- The Cargo size setting also applies when the native application crate is compiled on macOS. This branch has no macOS executable, signing verification or measured Mac size delta.
- `pnpm typecheck` passed. `pnpm test` passed on the repository's Node 22.13.0 with 750 passing and three skipped. The 16 native release-tool tests passed. The optimized Rust ranking oracle and both extracted installations' admission checks passed. The release launcher, settings, Deep Search and Raycast extension were exercised through their native windows.

To repeat the launcher and Settings measurement on a locally extracted build, pass its directory to the [PowerShell probe](windows-launcher-probe.ps1). The optional idle mode first leaves the process hidden for 60 seconds and measures activation by a second instance. The probe returns the temporary profile path with the samples.

```powershell
.\docs\performance\windows-launcher-probe.ps1 -InstallDirectory C:\bench\tezbar
.\docs\performance\windows-launcher-probe.ps1 -InstallDirectory C:\bench\tezbar -Idle
```
