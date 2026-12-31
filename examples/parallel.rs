//! Dispatch two independent consumers using the same immutable capture.
use spanvisor::{Goal, Limits, Need, ParallelLimits, Plan, Verdict};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut plan = Plan::new(1, 8, Goal::Prefix(8), Limits::default())?;
    plan.member(10, 0..8)?;
    let grant = plan.grant(10, 0..8, Need::Preview)?;
    let a = plan.request(&[grant.window(0..4)?])?;
    let b = plan.request(&[grant.window(2..8)?])?;
    let mut tap = plan.begin()?;
    tap.push(1, 0, b"abcdefgh")?;
    let delivery = tap.finish(1, Verdict::Unchecked)?;
    let workers = if cfg!(target_family = "wasm") { 1 } else { 2 };
    let results =
        delivery.process_parallel(vec![a, b], ParallelLimits { workers, jobs: 2 }, |windows| {
            windows.iter().map(|window| window.len()).sum::<usize>()
        })?;
    assert_eq!(results, vec![Ok(4), Ok(6)]);
    println!("{results:?}");
    Ok(())
}
