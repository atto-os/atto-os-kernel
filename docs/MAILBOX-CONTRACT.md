# Mailbox contract

`attos-kernel` models the kernel-side primitives every Atto OS actor depends
on: identities, bounded mailboxes, message envelopes, and capability grants.
Everything here is `core`-only (`#![no_std]`, zero dependencies) so it can
back a freestanding kernel image.

## Ordering

Events are ordered by `(tick, admission sequence)`:

- **tick** — the simulation time the message was admitted at.
- **admission sequence** — a finite counter assigned by the kernel in
  admission order. It breaks ties within a tick so two messages admitted at
  the same tick are delivered in admission order (FIFO within a tick).

`Mailbox<N>` keeps its buffer sorted on insert, so `recv` always yields the
minimum pending `(tick, seq)` without a search at receive time.

## Reject, do not wrap

| condition | result |
| --- | --- |
| mailbox full | `MailboxError::Overflow` — mailbox unchanged, nothing evicted |
| `tick <` clock watermark | `MailboxError::PastTick` — rejected, not clamped |
| empty `recv` | `None` — no progress, watermark unchanged |

The clock watermark only moves forward, on `recv`, to the received envelope's
tick. The admission counter is monotonic across receives: a `seq` is never
reused, so a receipt can reference messages unambiguously.

## Capabilities

`CapabilityTable` is deny-by-default and per-actor:

- an ungranted pair fails `check` with `NotGranted`;
- a revoked pair fails with `Revoked` (tracked separately, so the two are
  never confused — revoking one capability says nothing about another);
- re-granting after revoke clears the revoked record;
- a full table fails `grant` explicitly rather than dropping silently.

Actors hold no ambient authority: every privileged operation goes through a
granted capability.

## Conventions

- Model checks are not implementation proofs: green tests here show the
  model is self-consistent, not that a real kernel matches it.
- A pass claim requires a nonzero number of executed tests.
- Receipts are PASS / FAIL / UNSUPPORTED / NOT_EXECUTED.