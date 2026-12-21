//! The operator item the screen keeps from the one read of it, so a plan reads it again
//! only when the start did not.

mod common;
mod screen_rig;
mod support;

use std::cell::Cell;
use std::sync::Arc;

use drydock::screen::HeldItem;
use drydock_core::error::Error;

fn item() -> drydock::op::Item {
    screen_rig::operator_item(&[])
}

#[test]
fn an_item_read_on_demand_is_kept_for_every_later_get() {
    let held = HeldItem::default();
    let reads = Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        Ok(item())
    };

    let first = held.get(read).map_err(|e| e.message).unwrap();
    let second = held.get(read).map_err(|e| e.message).unwrap();

    assert_eq!(reads.get(), 1);
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn an_item_kept_from_the_unlock_is_given_without_a_read() {
    let held = HeldItem::default();
    held.keep(item());

    let got = held.get(|| panic!("the item was kept, so nothing is read"));

    assert!(got.is_ok());
}

#[test]
fn a_failed_read_is_returned_and_the_next_get_reads_again() {
    let held = HeldItem::default();

    let failed = held.get(|| Err(Error::failure("denied")));
    let again = held.get(|| Ok(item()));

    assert_eq!(failed.map(|_| ()).unwrap_err().message, "denied");
    assert!(again.is_ok());
}
