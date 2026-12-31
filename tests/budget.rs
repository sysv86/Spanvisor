use spanvisor::{
    BudgetedBeginError, CaptureBudget, Error, Goal, Limits, Need, Plan, Ticket, Verdict,
};

fn plan() -> (Plan, Ticket) {
    let mut plan = Plan::new(77, 8, Goal::Prefix(8), Limits::default()).unwrap();
    plan.member(1, 0..8).unwrap();
    let permit = plan.grant(1, 0..8, Need::Preview).unwrap();
    // Overlap counts against per-pass disclosure, but only once against payload.
    let ticket = plan
        .request(&[permit.window(0..6).unwrap(), permit.window(3..8).unwrap()])
        .unwrap();
    (plan, ticket)
}

#[test]
fn quota_transfers_to_delivery_until_payload_is_dropped() {
    let budget = CaptureBudget::new(8);
    let observer = budget.clone();
    let (plan, ticket) = plan();
    assert_eq!(plan.cost().disclosed, 11);
    let mut tap = plan.begin_with_budget(&budget).unwrap();
    tap.push(77, 0, b"abcdefgh").unwrap();
    let delivery = tap.finish(77, Verdict::Unchecked).unwrap();
    assert_eq!(observer.reserved(), 8);
    let actual = delivery.open(ticket).unwrap();
    assert_eq!(actual, [b"abcdef".as_slice(), b"defgh"]);
    drop(actual);
    assert_eq!(observer.reserved(), 8);
    drop(delivery);
    assert_eq!(observer.reserved(), 0);
}

#[test]
fn early_stop_keeps_original_reservation() {
    let budget = CaptureBudget::new(10);
    let (first, ticket) = plan();
    let mut tap = first.begin_with_budget(&budget).unwrap();
    tap.push(77, 0, b"ab").unwrap();
    let delivery = tap.stop_preview(77).unwrap();
    assert_eq!(delivery.cost().retained, 2);
    assert_eq!(delivery.open(ticket).unwrap_err(), Error::NotReached);
    assert_eq!(budget.reserved(), 8);
    let rejection = plan().0.begin_with_budget(&budget).err().unwrap();
    assert_eq!(
        rejection,
        BudgetedBeginError::Capacity {
            requested: 8,
            capacity: 10
        }
    );
    assert_eq!(budget.reserved(), 8);
    drop(delivery);
    drop(plan().0.begin_with_budget(&budget).unwrap());
    assert_eq!(budget.reserved(), 0);
}

#[test]
fn failure_and_abandonment_release_charge() {
    let budget = CaptureBudget::new(8);
    let mut tap = plan().0.begin_with_budget(&budget).unwrap();
    assert_eq!(tap.push(78, 0, b"ab"), Err(Error::Stale));
    // An aborted tap still owns its buffer until the host drops or consumes it.
    assert_eq!(budget.reserved(), 8);
    assert_eq!(
        tap.finish(77, Verdict::Unchecked).err(),
        Some(Error::Aborted)
    );
    assert_eq!(budget.reserved(), 0);
    drop(plan().0.begin_with_budget(&budget).unwrap());
    assert_eq!(budget.reserved(), 0);
    let tap = plan().0.begin_with_budget(&budget).unwrap();
    assert_eq!(tap.finish(77, Verdict::Passed).err(), Some(Error::Sequence));
    assert_eq!(budget.reserved(), 0);
}

#[test]
fn empty_capture_fits_zero_capacity_and_independent_budgets_are_separate() {
    let zero = CaptureBudget::new(0);
    let empty = Plan::new(1, 0, Goal::Prefix(0), Limits::default()).unwrap();
    let delivered = empty
        .begin_with_budget(&zero)
        .unwrap()
        .stop_preview(1)
        .unwrap();
    assert_eq!(delivered.cost().retained, 0);
    assert_eq!(zero.reserved(), 0);
    assert!(plan().0.begin_with_budget(&zero).is_err());
    let cap = CaptureBudget::new(8);
    let tap = plan().0.begin_with_budget(&cap).unwrap();
    assert_eq!(cap.capacity(), 8);
    assert_eq!(cap.reserved(), 8);
    assert_eq!(zero.reserved(), 0);
    drop(tap);
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn racing_admission_never_oversubscribes_and_drops_release_every_byte() {
    use std::sync::Barrier;
    use std::thread;
    let budget = CaptureBudget::new(24);
    let start = Barrier::new(13);
    let decided = Barrier::new(13);
    let release = Barrier::new(13);
    let admitted = thread::scope(|scope| {
        let threads: Vec<_> = (0..12)
            .map(|_| {
                scope.spawn(|| {
                    let (plan, _) = plan();
                    start.wait();
                    let tap = plan.begin_with_budget(&budget);
                    decided.wait();
                    release.wait();
                    tap.is_ok()
                })
            })
            .collect();
        start.wait();
        decided.wait();
        let charged = budget.reserved();
        release.wait();
        let admitted = threads
            .into_iter()
            .map(|t| usize::from(t.join().unwrap()))
            .sum::<usize>();
        assert_eq!(charged, 24);
        admitted
    });
    assert_eq!(admitted, 3);
    assert_eq!(budget.reserved(), 0);
}
