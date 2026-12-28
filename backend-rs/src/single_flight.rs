//! One caller at a time, without a lock held across an await.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct SingleFlight(AtomicBool);

impl SingleFlight {
    /// The right to run, or None while another caller holds it. Dropping the permit gives it
    /// back, which covers a request future dropped in the middle of its work (the client went
    /// away, a timeout fired): a flag cleared by hand after the await would stay raised.
    pub fn try_enter(&self) -> Option<Permit<'_>> {
        (!self.0.swap(true, Ordering::AcqRel)).then_some(Permit(&self.0))
    }
}

pub struct Permit<'a>(&'a AtomicBool);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
