//! All-or-nothing actions. The bus opens a transaction around each dispatch, and one around a
//! whole batch; a store joins it on its first write. If the control panics, everything that
//! joined goes back to where the transaction found it.
//!
//! It lives in thread-locals rather than in the app because every store write looks at it, and
//! outside a dispatch that must cost no more than reading a counter.
use guiraffe_gpui::{App, PanicPayload, catch_panic};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Something whose writes can be taken back.
pub trait Participant {
    /// The transaction at `depth` succeeded; its writes belong to the one around it.
    fn commit(&self, depth: u32, cx: &mut App);
    /// Take back everything written since joining the transaction at `depth`.
    fn roll_back(&self, depth: u32, cx: &mut App);
}

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static JOINED: RefCell<Vec<(u32, Rc<dyn Participant>)>> = const { RefCell::new(Vec::new()) };
}

/// How many transactions are open, 0 for none.
#[inline]
pub fn depth() -> u32 {
    DEPTH.get()
}

/// Take part in the transaction at `depth`. Call once for each open depth.
pub fn join(depth: u32, participant: Rc<dyn Participant>) {
    JOINED.with_borrow_mut(|joined| joined.push((depth, participant)));
}

/// An open transaction. Dropping it without an outcome closes it and changes nothing.
#[must_use]
pub(crate) struct Transaction(u32);

impl Transaction {
    pub(crate) fn begin() -> Self {
        let depth = DEPTH.get() + 1;
        DEPTH.set(depth);
        Self(depth)
    }

    pub(crate) fn commit(self, cx: &mut App) {
        let depth = self.0;
        while let Some(participant) = pop(depth) {
            participant.commit(depth, cx);
        }
    }

    #[cold]
    pub(crate) fn roll_back(self, cx: &mut App) {
        let depth = self.0;
        // Rolled back while still open, so a store refreshing its selections sees the
        // transactions it is really in.
        while let Some(participant) = pop(depth) {
            participant.roll_back(depth, cx);
        }
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        DEPTH.set(self.0 - 1);
        while pop(self.0).is_some() {}
    }
}

/// The last participant at `depth` or deeper. The borrow ends before the caller uses it.
fn pop(depth: u32) -> Option<Rc<dyn Participant>> {
    JOINED.with_borrow_mut(|joined| {
        joined
            .pop_if(|(at, _)| *at >= depth)
            .map(|(_, participant)| participant)
    })
}

/// Run `f` as one transaction. If it panics, its writes are already taken back when this
/// returns; the caller then reports the panic with [`App::report_panic`].
pub fn transact<R>(cx: &mut App, f: impl FnOnce(&mut App) -> R) -> Result<R, PanicPayload> {
    let transaction = Transaction::begin();
    let result = catch_panic(|| f(cx));
    match &result {
        Ok(_) => transaction.commit(cx),
        Err(_) => transaction.roll_back(cx),
    }
    result
}
