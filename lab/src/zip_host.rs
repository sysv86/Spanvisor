//! A local ZIP host, deliberately restricted to small in-memory snapshots.
use super::{Cost, Goal, Limits, Need, Plan, REV, Result, dimensions, drive, signature};
use std::io::Cursor;
use zip::ZipArchive;

#[derive(Debug)]
pub struct ZipReport {
    pub cost: Cost,
    pub kind: &'static str,
    pub image_size: Option<(usize, usize)>,
    pub calls: usize,
}

/// Check one reader-visible regular entry to EOF. Paths are never used as IDs.
/// The source byte slice must remain immutable for the duration of the call.
pub fn zip_member(snapshot: &[u8], index: usize) -> Result<ZipReport> {
    if snapshot.len() > 8 << 20 {
        return Err("ZIP input limit".into());
    }
    let mut archive = ZipArchive::new(Cursor::new(snapshot))?;
    if archive.len() > 4096 {
        return Err("ZIP entry limit".into());
    }
    let mut file = archive.by_index(index)?;
    if !file.is_file()
        || file.encrypted()
        || file.size() == 0
        || file
            .unix_mode()
            .is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000))
    {
        return Err("expected a nonempty, unencrypted regular file".into());
    }
    let len = file.size();
    let mut plan = Plan::new(
        REV,
        len,
        Goal::Check,
        Limits {
            decoded: 16 << 20,
            ..Limits::default()
        },
    )?;
    plan.member(index as u64, 0..len)?;
    let a = 0..len.min(512);
    let b = 0..len.min(4096);
    let sniff = plan.grant(index as u64, a.clone(), Need::Checked)?;
    let shape = plan.grant(index as u64, b.clone(), Need::Checked)?;
    let kind = plan.request(&[sniff.window(a)?])?;
    let size = plan.request(&[shape.window(b)?])?;
    let (out, calls) = drive(&mut file, len, true, Some(plan.begin()?))?;
    let out = out.ok_or("missing capture")?;
    Ok(ZipReport {
        cost: out.cost(),
        kind: signature(out.open(kind)?[0]),
        image_size: dimensions(out.open(size)?[0]),
        calls,
    })
}
