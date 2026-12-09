# Native timers, alarms and reminders

English phrases are parsed locally and conservatively. Enter activates the preview;
relative durations begin at activation, not while typing. No recurrence is supported.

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
