//! Count output bytes at the decoder boundary. No elapsed-time claims.
use flate2::bufread::GzDecoder;
use spanvisor_lab::{FILES, LENGTH, Result, SAMPLE, demo};
use std::io::{self, Read};

fn fresh_reader(prefix: Option<u64>) -> Result<u64> {
    let mut reader = GzDecoder::new(SAMPLE);
    let mut buffer = [0u8; 1024];
    let mut decoded = 0;
    let end = prefix.unwrap_or(LENGTH);
    while decoded < end {
        let n = (end - decoded).min(buffer.len() as u64) as usize;
        let got = reader.read(&mut buffer[..n])?;
        if got == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        decoded += got as u64;
    }
    if prefix.is_none() {
        assert_eq!(reader.read(&mut buffer[..1])?, 0);
    }
    Ok(decoded)
}

fn main() -> Result<()> {
    let primary = fresh_reader(None)?;
    // Artificial baseline with separate consumers and no shared cache.
    let sniff = fresh_reader(Some(FILES[0].0 + 32))?;
    let size = fresh_reader(Some(FILES[0].0 + 64))?;
    let encoding = fresh_reader(Some(FILES[1].0 + 256))?;
    let checked_ends = fresh_reader(None)?;
    let separate = primary + sniff + size + encoding + checked_ends;
    let shared = demo(None, 512, false)?;
    assert_eq!(shared.kind, Ok("image/bmp"));
    assert_eq!(shared.size, Ok(Some((96, 64))));
    assert_eq!(shared.charset, Ok(Some("windows-1251")));
    assert_eq!(shared.ends, Ok(true));
    assert_eq!(shared.cost.decoded, primary);
    println!("Scenario                                  Decoded bytes");
    println!("Primary check alone                       {primary:>13}");
    println!("Primary + four independent cold reads     {separate:>13}");
    println!(
        "Primary + four passive requests           {:>13}",
        shared.cost.decoded
    );
    println!(
        "Captured {} B, granted {} B",
        shared.cost.retained, shared.cost.disclosed
    );
    Ok(())
}
