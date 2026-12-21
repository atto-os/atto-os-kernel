//! `attos-kernel` — foundation kernel primitives for the Atto OS host model:
//! actor identities, bounded mailboxes ordered by `(tick, admission
//! sequence)`, message envelopes, and capability grants.
//!
//! Contract notes (see `docs/MAILBOX-CONTRACT.md`):
//! - events are ordered by `(tick, admission sequence)`;
//! - a full mailbox **rejects** overflow rather than dropping or wrapping;
//! - capabilities are explicit grants: allow/deny, no ambient authority;
//! - the crate is `core`-only by design (no allocations beyond the fixed
//!   mailbox buffers), so it can back a `no_std` freestanding kernel.

#![no_std]

// ---------------------------------------------------------------------------
// ActorId
// ---------------------------------------------------------------------------

/// Stable, ordered identifier for an actor. Opaque outside the kernel: ids
/// are assigned by the runtime and never reused within a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActorId(pub u64);

// ---------------------------------------------------------------------------
// MessageEnvelope
// ---------------------------------------------------------------------------

/// A message header: the tick at which the message was admitted and the
/// admission sequence number that breaks ties within a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageEnvelope {
    pub tick: u64,
    pub seq: u64,
}

impl MessageEnvelope {
    pub fn new(tick: u64, seq: u64) -> Self {
        Self { tick, seq }
    }
}

// ---------------------------------------------------------------------------
// Mailbox
// ---------------------------------------------------------------------------

/// Why a mailbox operation failed. Rejection is always explicit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailboxError {
    /// The mailbox is full: the message is rejected, not dropped silently
    /// and not wrapped onto older entries.
    Overflow { capacity: usize },
    /// A past tick relative to the mailbox's clock watermark: rejected, not
    /// clamped.
    PastTick { tick: u64, now: u64 },
}

/// A bounded FIFO inbox for one actor, holding up to `N` envelopes and
/// always yielding them in `(tick, seq)` order.
///
/// Backpressure policy: when full, [`Mailbox::push`] returns
/// [`MailboxError::Overflow`] and the mailbox is unchanged. The clock
/// watermark only moves forward on [`Mailbox::recv`]; admission of a tick
/// older than the watermark is rejected.
#[derive(Debug)]
pub struct Mailbox<const N: usize> {
    entries: [Option<MessageEnvelope>; N],
    /// Fixed-size slot per entry to keep `no_std` friendly; linear scan is
    /// fine for the small inboxes the kernel models.
    len: usize,
    /// Total admissions ever granted to this mailbox; never decreases, even
    /// when messages are received (so seq never repeats).
    admitted: u64,
    now: u64,
}

impl<const N: usize> Mailbox<N> {
    pub fn new() -> Self {
        Self {
            entries: [None; N],
            len: 0,
            admitted: 0,
            now: 0,
        }
    }

    /// Admission sequence cursor: the next `seq` a message admitted to this
    /// mailbox will carry. Deterministic and monotonic; the kernel assigns
    /// it, callers cannot forge it.
    pub fn next_seq(&self) -> u64 {
        self.admitted
    }

    /// Current clock watermark.
    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        N
    }

    /// Admit a message. Rejected on overflow (mailbox unchanged) or when the
    /// tick is strictly older than the watermark.
    pub fn push(&mut self, tick: u64) -> Result<MessageEnvelope, MailboxError> {
        if tick < self.now {
            return Err(MailboxError::PastTick { tick, now: self.now });
        }
        if self.len == N {
            return Err(MailboxError::Overflow { capacity: N });
        }
        let env = MessageEnvelope::new(tick, self.admitted);
        // Keep the buffer sorted by (tick, seq): insert before the first
        // strictly greater entry. Ties keep admission order (seq increases).
        let mut at = self.len;
        while at > 0 && self.entries[at - 1].is_some_and(|e| e > env) {
            self.entries[at] = self.entries[at - 1];
            at -= 1;
        }
        self.entries[at] = Some(env);
        self.len += 1;
        self.admitted += 1;
        Ok(env)
    }

    /// Receive the pending message with the smallest `(tick, seq)`, moving
    /// the watermark to its tick. `None` when empty (no progress).
    pub fn recv(&mut self) -> Option<MessageEnvelope> {
        if self.len == 0 {
            return None;
        }
        // The buffer is sorted, so the minimum is the first `Some` slot.
        let at = (0..self.len).find(|&i| self.entries[i].is_some())?;
        let env = self.entries[at].expect("checked Some above");
        self.entries[at] = None;
        // Compact.
        for i in at..self.len - 1 {
            self.entries[i] = self.entries[i + 1];
        }
        self.entries[self.len - 1] = None;
        self.len -= 1;
        self.now = env.tick;
        Some(env)
    }
}

impl<const N: usize> Default for Mailbox<N> {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Capability grants
// ---------------------------------------------------------------------------

/// A named capability. The kernel's grant table is the only source of
/// authority; actors hold no ambient power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    SpawnActor,
    SendMail,
    ReadClock,
    AllocateMemory,
    IoUart,
}

/// Why a capability check failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityError {
    /// The actor was never granted this capability.
    NotGranted,
    /// The grant was explicitly revoked.
    Revoked,
}

/// Explicit capability grants per actor. Deny-by-default: an ungranted
/// capability fails [`CapabilityTable::check`]. Revoked pairs are tracked
/// separately so `check` can distinguish "never granted" from "revoked".
#[derive(Debug, Default)]
pub struct CapabilityTable {
    granted: [Option<(ActorId, Capability)>; 16],
    revoked: [Option<(ActorId, Capability)>; 16],
}

impl CapabilityTable {
    pub fn grant(&mut self, actor: ActorId, cap: Capability) -> bool {
        if self.contains(actor, cap) {
            return false; // idempotent: already granted
        }
        // A re-grant after revoke clears the revoked record.
        if let Some(at) = (0..16).find(|&i| self.revoked[i] == Some((actor, cap))) {
            self.revoked[at] = None;
        }
        if let Some(at) = (0..16).find(|&i| self.granted[i].is_none()) {
            self.granted[at] = Some((actor, cap));
            true
        } else {
            false // table full: explicit failure, no silent drop
        }
    }

    pub fn revoke(&mut self, actor: ActorId, cap: Capability) -> bool {
        if let Some(at) = (0..16).find(|&i| self.granted[i] == Some((actor, cap))) {
            self.granted[at] = None;
            if let Some(slot) = (0..16).find(|&i| self.revoked[i].is_none()) {
                self.revoked[slot] = Some((actor, cap));
            }
            return true;
        }
        false
    }

    pub fn contains(&self, actor: ActorId, cap: Capability) -> bool {
        (0..16).any(|i| self.granted[i] == Some((actor, cap)))
    }

    pub fn check(&self, actor: ActorId, cap: Capability) -> Result<(), CapabilityError> {
        if self.contains(actor, cap) {
            return Ok(());
        }
        if (0..16).any(|i| self.revoked[i] == Some((actor, cap))) {
            Err(CapabilityError::Revoked)
        } else {
            Err(CapabilityError::NotGranted)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_id_orders_stably() {
        let a = ActorId(1);
        let b = ActorId(2);
        assert!(a < b);
        assert_ne!(a, b);
    }

    #[test]
    fn mailbox_recv_is_ordered_by_tick_then_seq() {
        let mut mb: Mailbox<4> = Mailbox::new();
        // Admit out of order: (4,0) first, then (1,1), then (4,2).
        mb.push(4).unwrap();
        mb.push(1).unwrap();
        mb.push(4).unwrap();
        // Sorted insertion keeps (1,1) ahead of (4,0) and (4,2).
        assert_eq!(mb.recv(), Some(MessageEnvelope::new(1, 1)));
        assert_eq!(mb.recv(), Some(MessageEnvelope::new(4, 0)));
        assert_eq!(mb.recv(), Some(MessageEnvelope::new(4, 2)));
        assert_eq!(mb.recv(), None);
        assert_eq!(mb.now(), 4);
    }

    #[test]
    fn mailbox_overflow_rejects_and_leaves_state() {
        let mut mb: Mailbox<2> = Mailbox::new();
        mb.push(0).unwrap();
        mb.push(1).unwrap();
        assert_eq!(mb.push(2), Err(MailboxError::Overflow { capacity: 2 }));
        // Rejected message did not evict or wrap anything.
        assert_eq!(mb.len(), 2);
        assert_eq!(mb.recv(), Some(MessageEnvelope::new(0, 0)));
        assert_eq!(mb.recv(), Some(MessageEnvelope::new(1, 1)));
    }

    #[test]
    fn mailbox_past_tick_rejected_not_clamped() {
        let mut mb: Mailbox<4> = Mailbox::new();
        mb.push(5).unwrap();
        mb.recv().unwrap(); // now = 5
        assert_eq!(mb.push(4), Err(MailboxError::PastTick { tick: 4, now: 5 }));
        // Equal tick is fine (>= watermark).
        assert_eq!(mb.push(5).unwrap().tick, 5);
    }

    #[test]
    fn mailbox_empty_recv_makes_no_progress() {
        let mut mb: Mailbox<2> = Mailbox::new();
        assert_eq!(mb.recv(), None);
        assert_eq!(mb.now(), 0);
        assert!(mb.is_empty());
    }

    #[test]
    fn mailbox_seq_never_repeats_after_recv() {
        let mut mb: Mailbox<2> = Mailbox::new();
        assert_eq!(mb.push(0).unwrap().seq, 0);
        mb.recv(); // watermark moves to 0, mailbox empty again
        // The admission counter is monotonic across receives: seq 1, not 0.
        assert_eq!(mb.push(1).unwrap().seq, 1);
        assert_eq!(mb.next_seq(), 2);
    }

    #[test]
    fn capabilities_deny_by_default_then_allow() {
        let mut caps = CapabilityTable::default();
        let a = ActorId(7);
        assert_eq!(caps.check(a, Capability::SendMail), Err(CapabilityError::NotGranted));
        assert!(caps.grant(a, Capability::SendMail));
        assert_eq!(caps.check(a, Capability::SendMail), Ok(()));
        // Other capabilities still denied for the same actor.
        assert_eq!(caps.check(a, Capability::SpawnActor), Err(CapabilityError::NotGranted));
        // Grant is idempotent, revoke reports removal.
        assert!(!caps.grant(a, Capability::SendMail));
        assert!(caps.revoke(a, Capability::SendMail));
        assert_eq!(caps.check(a, Capability::SendMail), Err(CapabilityError::Revoked));
        // Revocation is per-pair: another capability of the same actor was
        // never granted and is still reported as such, not "revoked".
        assert_eq!(caps.check(a, Capability::SpawnActor), Err(CapabilityError::NotGranted));
        assert!(!caps.revoke(a, Capability::SendMail));
    }

    #[test]
    fn grants_are_per_actor() {
        let mut caps = CapabilityTable::default();
        caps.grant(ActorId(1), Capability::ReadClock);
        assert!(caps.contains(ActorId(1), Capability::ReadClock));
        assert!(!caps.contains(ActorId(2), Capability::ReadClock));
    }
}