//! Observe an existing bounded decoded stream from standard input.
use spanvisor::{CaptureReader, Goal, Limits, Need, Plan};
use std::io::{self, Read};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let length: u64 = std::env::args()
        .nth(1)
        .ok_or("usage: stream_preview <primary-prefix-bytes>")?
        .parse()?;
    let limits = Limits::default();
    if length == 0 || length > limits.decoded {
        return Err("choose a nonzero primary prefix within the decoded budget".into());
    }
    // The logical stream here is the primary job's bounded prefix, not the
    // entire input. A shorter input is an error, not a successful full read.
    let header = length.min(16);
    let mut plan = Plan::new(1, length, Goal::Prefix(length), limits)?;
    plan.member(0, 0..length)?;
    let grant = plan.grant(0, 0..header, Need::Preview)?;
    let ticket = plan.request(&[grant.window(0..header)?])?;

    let input = io::stdin();
    let mut primary = input.lock().take(length);
    let mut observed = CaptureReader::new(&mut primary, plan, 1);
    // This is the host's primary operation. In a real app the sink may be
    // a parser, searcher, writer, or decoder output consumer.
    let count = io::copy(&mut observed, &mut io::sink())?;
    if count != length {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    let delivery = observed.finish_preview(1)?;
    let views = delivery.open(ticket)?;
    println!(
        "Primary bytes: {count}, retained bytes: {}",
        delivery.cost().retained
    );
    print!("Authorized header:");
    for byte in views[0] {
        print!(" {byte:02x}");
    }
    println!();
    Ok(())
}
