# Native timers, alarms and reminders

English phrases are parsed locally and conservatively. Enter activates the preview;
relative durations begin at activation, not while typing. No recurrence is supported.

`Timers` (`open-timers`) is a built-in native command, available in search and
command hotkey settings without installing an extension. Its standard utility list
has a filter and nonempty Running, Paused, Scheduled and Finished sections. Running
relative timers (including “remind me in …”) support Pause/Resume and Delete;
clock-time alarms/reminders support Delete; finished entries support Dismiss.
Enter performs the selected row's primary action, Cmd/Ctrl+Backspace deletes or
dismisses immediately, Cmd/Ctrl+K opens actions, and Escape returns to search.
Countdown rendering ticks once a second only while the screen is visible. The
footer's native rows open this screen; their quiet Pause/Resume and Delete controls
act in place without closing the popover. The `timers` query still lists native
entries before ordinary search results. Store/legacy timer extensions remain separate.

- Wall-clock alarms/reminders resolve in the current local timezone at activation
  and store a fixed UTC deadline. Packaged macOS uses a one-shot calendar trigger,
  with Gregorian UTC components, for that instant. Changing timezone afterwards
  does not reinterpret the alarm as a new local time. Ambiguous DST times use the
  first future occurrence; unqualified alarms skip a nonexistent day, while an
  explicit invalid today/tomorrow is rejected.
- Relative timers/reminders use a one-shot elapsed-interval OS trigger. The stored
  UTC deadline is also used for restart recovery and the in-process fallback.
  Manual clock adjustments can therefore change fallback remaining time; this
  is not a monotonic-clock or device-wake guarantee.
- Scheduled notifications depend on system permission, Focus and sound settings.
  They do not wake a shut-down/sleeping device. Development/bundleless builds,
  denied permission and platforms without scheduled-notification support provide
  only the while-Tezbar-is-running fallback. Set-time fallback notices survive
  launcher focus loss and appear on the next open. Management rows retain delivery
  status. No packaged macOS or Windows runtime acceptance is implied by unit tests.

The bounded versioned store is written atomically; corrupt/unsupported stores are
not replaced. Scheduling first persists the pending entry, releases the store lock
for OS authorization/submission, then acknowledges OS ownership. Recovery queries
pending and delivered native notification identities after a failed acknowledgement.
Duplicate creation identities do not resubmit. An in-flight submission owns its
expiry decision until it completes, so other due timers and management remain live.

Pause first durably stores the frozen remaining milliseconds, `state=paused` and
`pause_cleanup=true`, then removes the OS request. Paused entries never expire or
fall back, including after restart and failed removal. Reconciliation retries the
pending removal at the existing bounded cadence; cleanup failures are reported to
the caller and logged, and the entry remains paused, not silently resumed. As with
cancellation, cleanup is intentionally retained until the host confirms removal
(rather than abandoning an outstanding notification after a retry count). Pause
cannot retract a notification already presented by the OS. Resume is blocked until
cleanup and any in-flight submission finish; it durably sets a new deadline from
the frozen duration and uses the same unlocked OS submission/acknowledgement path
as creation. Re-pausing or deleting during that submission fences its acknowledgement
and removes its newly accepted request. New pause fields default when loading old
v1 stores; the existing 64-pending/256-total/512 KiB bounds and 12-hour history apply.

Cancellation first commits `cancel_requested` before removing an OS request. The
intent survives a failed final deletion or process exit and suppresses fallback
while cleanup is retried. An in-flight submission retains that intent until it can
remove its newly accepted request. Cancellation errors remain retryable; cancellation
cannot retract a notification already presented by the OS. `scheduled=false` does
not prove the OS has no request: acceptance may still be in flight or unacknowledged.
Core therefore requires host-confirmed removal even in that state. Only hosts that
cannot schedule future native timer requests (currently Windows, unsupported hosts,
and bundleless macOS) treat native delivered-toast cleanup as best effort; legacy
extension removal errors are preserved. At expiry fallback is
claimed durably before delivery, at most once, and suppressed when over 60 seconds
late. This deliberately prefers no duplicate/late sound to guaranteed delivery after
a crash between durable claim and alert presentation.
