use spanvisor::{
    Delivery, Error, Goal, Limits, Need, ParallelError, ParallelJobError, ParallelLimits, Plan,
    Ticket, Verdict,
};
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
#[cfg(not(target_family = "wasm"))]
use std::time::{Duration, Instant};

fn fixture(data: &[u8]) -> (Delivery, Vec<Ticket>) {
    let len = data.len() as u64;
    let mut plan = Plan::new(73, len, Goal::Prefix(len), Limits::default()).unwrap();
    plan.member(1, 0..len).unwrap();
    let grant = plan.grant(1, 0..len, Need::Preview).unwrap();
    let tickets = (0..len)
        .map(|index| {
            plan.request(&[grant.window(index..index + 1).unwrap()])
                .unwrap()
        })
        .collect();
    let mut tap = plan.begin().unwrap();
    tap.push(73, 0, data).unwrap();
    (tap.finish(73, Verdict::Unchecked).unwrap(), tickets)
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn execution_is_concurrent_bounded_and_results_are_ordered() {
    let data = b"abcdefghijklmno";
    let (delivery, tickets) = fixture(data);
    let active = AtomicUsize::new(0);
    let max_active = AtomicUsize::new(0);
    let first_started = AtomicBool::new(false);
    let second_started = AtomicBool::new(false);
    let results = delivery
        .process_parallel(
            tickets,
            ParallelLimits {
                workers: 3,
                jobs: 15,
            },
            |parts| {
                let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_active.fetch_max(count, Ordering::SeqCst);

                // The first ordered job waits for the second callback to run.
                // A timeout catches a serial fallback without hanging the suite.
                let byte = parts[0][0];
                if byte == b'a' {
                    first_started.store(true, Ordering::SeqCst);
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !second_started.load(Ordering::SeqCst) && Instant::now() < deadline {
                        thread::yield_now();
                    }
                } else if byte == b'b' {
                    second_started.store(true, Ordering::SeqCst);
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !first_started.load(Ordering::SeqCst) && Instant::now() < deadline {
                        thread::yield_now();
                    }
                }
                active.fetch_sub(1, Ordering::SeqCst);
                (byte, second_started.load(Ordering::SeqCst))
            },
        )
        .unwrap();
    assert_eq!(results[0], Ok((b'a', true)));
    assert_eq!(
        results
            .into_iter()
            .map(|result| result.unwrap().0)
            .collect::<Vec<_>>(),
        data
    );
    assert!((2..=3).contains(&max_active.load(Ordering::SeqCst)));
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[test]
fn only_valid_and_reached_tickets_invoke_callbacks() {
    let mut plan = Plan::new(73, 8, Goal::Prefix(8), Limits::default()).unwrap();
    plan.member(1, 0..8).unwrap();
    let grant = plan.grant(1, 0..8, Need::Preview).unwrap();
    let reached = plan.request(&[grant.window(0..1).unwrap()]).unwrap();
    let partial_bundle = plan
        .request(&[grant.window(0..1).unwrap(), grant.window(6..8).unwrap()])
        .unwrap();
    let mut tap = plan.begin().unwrap();
    tap.push(73, 0, b"ab").unwrap();
    let delivery = tap.stop_preview(73).unwrap();

    // Same source identity is not a substitute for the same pass capability.
    let (_, mut foreign_tickets) = fixture(b"x");
    let foreign = foreign_tickets.pop().unwrap();
    let calls = AtomicUsize::new(0);
    let results = delivery
        .process_parallel(
            vec![foreign, reached, partial_bundle],
            ParallelLimits {
                workers: if cfg!(target_family = "wasm") { 1 } else { 3 },
                jobs: 3,
            },
            |parts| {
                assert_eq!(parts, [b"a".as_slice()]);
                calls.fetch_add(1, Ordering::SeqCst);
                parts[0][0]
            },
        )
        .unwrap();
    assert_eq!(
        results,
        [
            Err(ParallelJobError::Delivery(Error::Foreign)),
            Ok(b'a'),
            Err(ParallelJobError::Delivery(Error::NotReached)),
        ]
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
#[cfg(panic = "unwind")]
fn callback_panic_is_a_job_failure_not_a_batch_failure() {
    let (delivery, tickets) = fixture(b"abc");
    let results = delivery
        .process_parallel(
            tickets,
            ParallelLimits {
                workers: if cfg!(target_family = "wasm") { 1 } else { 2 },
                jobs: 3,
            },
            |parts| {
                let byte = parts[0][0];
                assert_ne!(byte, b'b', "synthetic callback failure");
                byte
            },
        )
        .unwrap();
    assert_eq!(
        results,
        [Ok(b'a'), Err(ParallelJobError::Panicked), Ok(b'c')]
    );
}

#[test]
fn invalid_or_excessive_limits_refuse_before_processing() {
    let calls = AtomicUsize::new(0);
    let callback = |_: &[&[u8]]| calls.fetch_add(1, Ordering::SeqCst);
    for limits in [
        ParallelLimits {
            workers: 0,
            jobs: 2,
        },
        ParallelLimits {
            workers: 1,
            jobs: 0,
        },
        ParallelLimits {
            workers: ParallelLimits::MAX_WORKERS + 1,
            jobs: 2,
        },
        ParallelLimits {
            workers: 1,
            jobs: ParallelLimits::MAX_JOBS + 1,
        },
    ] {
        let (delivery, tickets) = fixture(b"ab");
        assert_eq!(
            delivery.process_parallel(tickets, limits, callback),
            Err(ParallelError::InvalidLimits)
        );
    }
    let (delivery, tickets) = fixture(b"ab");
    assert_eq!(
        delivery.process_parallel(
            tickets,
            ParallelLimits {
                workers: 1,
                jobs: 1
            },
            callback
        ),
        Err(ParallelError::TooManyJobs {
            submitted: 2,
            limit: 1
        })
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn serial_and_single_job_batches_do_not_spawn_threads() {
    let caller = thread::current().id();
    let (delivery, tickets) = fixture(b"ab");
    let results = delivery
        .process_parallel(
            tickets,
            ParallelLimits {
                workers: 1,
                jobs: 2,
            },
            |_| thread::current().id(),
        )
        .unwrap();
    assert_eq!(results, [Ok(caller), Ok(caller)]);

    let (delivery, tickets) = fixture(b"x");
    let results = delivery
        .process_parallel(tickets, ParallelLimits::default(), |_| {
            thread::current().id()
        })
        .unwrap();
    assert_eq!(results, [Ok(caller)]);

    let results = delivery
        .process_parallel(Vec::new(), ParallelLimits::default(), |_| {
            panic!("empty batches must not invoke callback");
        })
        .unwrap();
    assert!(results.is_empty());
}

#[test]
fn overlapping_views_borrow_the_same_capture_without_copying() {
    let mut plan = Plan::new(1, 4, Goal::Prefix(4), Limits::default()).unwrap();
    plan.member(0, 0..4).unwrap();
    let grant = plan.grant(0, 0..4, Need::Preview).unwrap();
    let a = plan.request(&[grant.window(0..3).unwrap()]).unwrap();
    let b = plan.request(&[grant.window(1..3).unwrap()]).unwrap();
    let mut tap = plan.begin().unwrap();
    tap.push(1, 0, b"abcd").unwrap();
    let delivery = tap.finish(1, Verdict::Unchecked).unwrap();
    let results = delivery
        .process_parallel(
            vec![a, b],
            ParallelLimits {
                workers: if cfg!(target_family = "wasm") { 1 } else { 2 },
                jobs: 2,
            },
            |parts| (parts[0].as_ptr() as usize, parts[0].len()),
        )
        .unwrap();
    let (a, b) = (results[0].unwrap(), results[1].unwrap());
    assert_eq!(b.0, a.0 + 1);
    assert_eq!((a.1, b.1), (3, 2));
    assert_eq!(delivery.cost().retained, 3);
}

#[test]
#[cfg(target_family = "wasm")]
fn wasm_rejects_genuinely_parallel_batch_without_calling_callback() {
    let (delivery, tickets) = fixture(b"ab");
    assert_eq!(
        delivery.process_parallel(tickets, ParallelLimits::default(), |_| ()),
        Err(ParallelError::Unsupported)
    );
}

#[test]
fn indexed_dispatch_preserves_consumer_identity_and_order() {
    let (delivery, tickets) = fixture(b"abcd");
    let result = delivery
        .process_parallel_indexed(
            tickets,
            ParallelLimits {
                workers: if cfg!(target_family = "wasm") { 1 } else { 3 },
                jobs: 4,
            },
            |index, parts| (index, parts[0][0] + index as u8),
        )
        .unwrap();
    assert_eq!(
        result,
        [Ok((0, b'a')), Ok((1, b'c')), Ok((2, b'e')), Ok((3, b'g'))]
    );
}
