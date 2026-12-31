//! Revocable input authority. Queue registrations are owned by readers, not
//! queues: a registration pins queues for wakeup but is unlinked before the
//! reader releases its queue. This breaks the token/queue reference cycle.
//! Producers never acquire the registration lock. Ancestor checks are iterative.
use crate::{
    fs_ref::{Pending, Retire, Strong},
    heap::Owned,
    vfs::Sleeping,
};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

pub const ACTIVE: u8 = 1;
pub const SUSPENDED: u8 = 2;
pub const RELEASED: u8 = 3;
pub const REVOKED: u8 = 4;
static IDS: AtomicU64 = AtomicU64::new(1);

pub struct Life(
    pub AtomicBool,
    pub(crate) Sleeping<Option<Owned<crate::console_session::OfferWatch>>>,
);
impl Retire for Life {
    fn retire(&mut self, _: &mut Pending) {
        assert!(self.1.get_mut().is_none());
    }
}
pub struct Gate(pub Sleeping<()>);
impl Retire for Gate {
    fn retire(&mut self, _: &mut Pending) {}
}
pub struct Token {
    pub gate: Strong<Gate>,
    pub id: u64,
    pub leader: Strong<Life>,
    pub parent: Option<Strong<Token>>,
    pub state: AtomicU8,
    watches: Sleeping<Option<Owned<Watch>>>,
}
#[derive(Clone)]
pub enum Queue {
    Seat(Strong<crate::seat::Queue>),
    Raw(Strong<crate::input::Subscription>),
    SeatOwner(Strong<crate::seat::Owner>, Strong<Token>),
}
impl Queue {
    fn notify(&self) {
        match self {
            Self::Seat(q) => q.notify(),
            Self::Raw(q) => q.notify(),
            Self::SeatOwner(owner, token) => {
                if !token.live() {
                    owner.retire_bindings(token.id);
                }
            }
        }
    }
}
struct Watch {
    id: u64,
    queue: Queue,
    next: Option<Owned<Watch>>,
}
pub struct Registration {
    token: Strong<Token>,
    id: u64,
}
impl Drop for Registration {
    fn drop(&mut self) {
        let mut at = Some(&self.token);
        while let Some(token) = at {
            let mut watches = token.watches.cleanup();
            let mut link = &mut *watches;
            while link.as_ref().is_some_and(|w| w.id != self.id) {
                link = &mut link.as_mut().unwrap().next;
            }
            let old = link.take().map(|mut w| {
                *link = w.next.take();
                w
            });
            drop(watches);
            drop(old);
            at = token.parent.as_ref();
        }
    }
}
impl Retire for Token {
    fn retire(&mut self, pending: &mut Pending) {
        assert!(self.watches.get_mut().is_none());
        pending.release(self.parent.take());
    }
}
impl Token {
    #[cfg(feature = "console-tests")]
    pub(crate) fn test_blocked(&self) -> bool {
        let watches = self.watches.cleanup();
        let mut at = watches.as_deref();
        while let Some(w) = at {
            let blocked = match &w.queue {
                Queue::Seat(q) => q.test_blocked(),
                Queue::Raw(q) => q.test_blocked(),
                Queue::SeatOwner(..) => false,
            };
            if blocked {
                return true;
            }
            at = w.next.as_deref();
        }
        false
    }

    pub fn new(
        leader: Strong<Life>,
        parent: Option<Strong<Token>>,
        state: u8,
    ) -> Result<Strong<Self>, i64> {
        let id = IDS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| -75)?;
        let gate = if let Some(p) = &parent {
            p.gate.clone()
        } else {
            Strong::new(Gate(Sleeping::new(()))).map_err(|_| -12)?
        };
        Strong::new(Self {
            gate,
            id,
            leader,
            parent,
            state: AtomicU8::new(state),
            watches: Sleeping::new(None),
        })
        .map_err(|_| -12)
    }
    /// A suspended ancestor is live; terminal ancestry never regains authority.
    pub fn live(&self) -> bool {
        let mut at = Some(self);
        while let Some(t) = at {
            if !t.leader.0.load(Ordering::Acquire) || t.state.load(Ordering::Acquire) >= RELEASED {
                return false;
            }
            at = t.parent.as_deref();
        }
        true
    }
    pub fn active(&self) -> bool {
        self.state.load(Ordering::Acquire) == ACTIVE && self.live()
    }
    pub fn register(token: &Strong<Self>, queue: Queue) -> Result<Registration, i64> {
        let id = IDS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| -75)?;
        let registration = Registration {
            token: token.clone(),
            id,
        };
        let mut at = Some(token);
        while let Some(t) = at {
            let mut watch = Owned::new(Watch {
                id,
                queue: queue.clone(),
                next: None,
            })
            .map_err(|_| -12)?;
            let mut watches = t.watches.lock().map_err(crate::filesystem::errno)?;
            watch.next = watches.take();
            *watches = Some(watch);
            at = t.parent.as_ref();
        }
        Ok(registration)
    }
    /// First terminal cause wins. Wake all descendants' blocked queue operations.
    pub fn end(&self, cause: u8) {
        let _effects = self.gate.0.cleanup();
        let _ = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |s| {
                (s < RELEASED).then_some(cause)
            });
        self.notify();
        let _ = crate::i8042::drain_leds();
    }
    pub fn notify(&self) {
        // The list lock pins queue backing through each bounded notification.
        let watches = self.watches.cleanup();
        let mut at = watches.as_deref();
        while let Some(w) = at {
            w.queue.notify();
            at = w.next.as_deref();
        }
    }
}
