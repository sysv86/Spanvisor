//! The owner planned to consume 12 bytes of this 16-byte decoded stream.
use spanvisor::{Error, Goal, Limits, Need, Plan, Verdict};

fn main() -> Result<(), Error> {
    let mut plan = Plan::new(42, 16, Goal::Prefix(12), Limits::default())?;
    plan.member(0, 0..8)?;
    plan.member(1, 8..16)?;
    let kind = plan.grant(0, 0..4, Need::Preview)?;
    let thumbnail = plan.grant(0, 0..8, Need::Preview)?;
    let text = plan.grant(1, 0..8, Need::Preview)?;

    let a = plan.request(&[kind.window(0..4)?])?;
    let b = plan.request(&[thumbnail.window(0..8)?, text.window(1..3)?])?;
    let refusal = plan.request(&[text.window(4..8)?]).err();
    assert_eq!(refusal, Some(Error::WouldExtend { by: 4 }));
    println!("deferred {refusal:?}");
    let mut tap = plan.begin()?;
    for (offset, chunk) in b"HEADdataNOTE".chunks(3).enumerate() {
        tap.push(42, (offset * 3) as u64, chunk)?;
    }
    let delivery = tap.finish(42, Verdict::Unchecked)?;
    assert_eq!(delivery.open(a)?, [b"HEAD"]);
    assert_eq!(delivery.open(b)?, [b"HEADdata".as_slice(), b"OT"]);
    println!("{:?}", delivery.cost());
    Ok(())
}
