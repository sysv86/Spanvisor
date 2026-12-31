//! Opt-in integration with real compressed member readers from the lab.

use super::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use spanvisor::{Budget, CaptureBudget};
use std::io::Write;
use tar::{Archive, Builder, Header};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn fixture() -> Vec<u8> {
    let mut text = b"title\nneedle found\n".to_vec();
    // Deterministic, printable data (not an archive from a real user).
    let mut state = 0xa231_e7d3u32;
    for i in 0..128 * 1024 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        text.push(if i % 64 == 63 {
            b'\n'
        } else {
            b'a' + (state % 26) as u8
        });
    }
    text.extend_from_slice(b"\nend!\n");
    text
}

#[derive(Debug, PartialEq, Eq)]
struct Scan {
    result: Option<LineMatch>,
    calls: Vec<Call>,
    decoded: u64,
    source_position: u64,
}

#[derive(Clone, Copy)]
enum CaptureMode {
    Disabled,
    Enabled,
    Refused,
}

/// Same Scanner used for every path. Only the optional view broker differs.
fn read_member(reader: impl Read, data: &[u8], mode: CaptureMode, needle: &str) -> Scan {
    let size = data.len() as u64;
    let mut traced = TraceReader::new(reader, 10);
    let result = if matches!(mode, CaptureMode::Enabled) {
        let (plan, preview, pair) = plan_with_tickets(size, size);
        let mut capture = CaptureReader::new(&mut traced, plan, REVISION);
        let result = scan_reader(&mut capture, needle, true, size).unwrap();
        let delivery = capture.finish_preview(REVISION).unwrap();
        assert_eq!(delivery.verdict(), Verdict::Unchecked);
        assert_eq!(delivery.open(preview).unwrap(), [&data[..5]]);
        if result.is_some() {
            assert_eq!(delivery.open(pair.unwrap()), Err(Error::NotReached));
        } else {
            assert_eq!(
                delivery.open(pair.unwrap()).unwrap(),
                [&data[..5], &data[data.len() - 4..]]
            );
        }
        result
    } else if matches!(mode, CaptureMode::Refused) {
        let (plan, _, _) = plan_with_tickets(size, size);
        let budget = CaptureBudget::new(0);
        let mut capture = CaptureReader::new_with_budget(&mut traced, plan, REVISION, &budget);
        let result = scan_reader(&mut capture, needle, true, size).unwrap();
        assert_eq!(
            capture.finish_preview(REVISION).err(),
            Some(CaptureError::Observer(Error::Limit(Budget::Retained)))
        );
        assert_eq!(budget.reserved(), 0);
        result
    } else {
        scan_reader(&mut traced, needle, true, size).unwrap()
    };
    let decoded = traced
        .calls
        .iter()
        .map(|call| call.returned.unwrap() as u64)
        .sum();
    Scan {
        result,
        calls: traced.calls,
        decoded,
        source_position: 0, // filled after member is dropped
    }
}

fn tar_gzip(data: &[u8]) -> Vec<u8> {
    let compressor = GzEncoder::new(Vec::new(), Compression::default());
    let mut tar = Builder::new(compressor);
    let mut header = Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(data.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, "sample.txt", data).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

fn scan_tar_gzip(archive: &[u8], data: &[u8], mode: CaptureMode, needle: &str) -> Scan {
    let mut archive = Archive::new(GzDecoder::new(Cursor::new(archive)));
    let mut result = {
        let mut entries = archive.entries().unwrap();
        let mut entry = entries.next().unwrap().unwrap();
        assert_eq!(entry.size(), data.len() as u64);
        read_member(&mut entry, data, mode, needle)
    };
    result.source_position = archive.into_inner().into_inner().position();
    result
}

fn zip_fixture(data: &[u8]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "sample.txt",
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )
    .unwrap();
    zip.write_all(data).unwrap();
    zip.finish().unwrap().into_inner()
}

fn scan_zip(archive: &[u8], data: &[u8], mode: CaptureMode, needle: &str) -> Scan {
    let mut archive = ZipArchive::new(Cursor::new(archive)).unwrap();
    let mut result = {
        let mut entry = archive.by_index(0).unwrap();
        assert_eq!(entry.size(), data.len() as u64);
        read_member(&mut entry, data, mode, needle)
    };
    result.source_position = archive.into_inner().position();
    result
}

fn compare(data: &[u8], mut scan: impl FnMut(CaptureMode, &str) -> Scan) {
    let early = scan(CaptureMode::Disabled, "needle");
    assert_eq!(early, scan(CaptureMode::Enabled, "needle"));
    assert_eq!(early, scan(CaptureMode::Refused, "needle"));
    assert_eq!(early.result.unwrap().line, 2);
    assert_eq!(early.decoded, 20);
    let no_match = scan(CaptureMode::Disabled, "~impossible~");
    assert_eq!(no_match, scan(CaptureMode::Enabled, "~impossible~"));
    assert_eq!(no_match, scan(CaptureMode::Refused, "~impossible~"));
    assert!(no_match.result.is_none());
    assert_eq!(no_match.decoded, data.len() as u64);
}

#[test]
fn tar_gzip_member_uses_identical_decoder_reads() {
    let data = fixture();
    let archive = tar_gzip(&data);
    compare(&data, |mode, needle| {
        scan_tar_gzip(&archive, &data, mode, needle)
    });
}

#[test]
fn zip_deflated_member_uses_identical_decoder_reads() {
    let data = fixture();
    let archive = zip_fixture(&data);
    compare(&data, |mode, needle| {
        scan_zip(&archive, &data, mode, needle)
    });
}
