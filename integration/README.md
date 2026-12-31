# KArchiver Sift integration

This example runs against the actual KArchiver Rust content-search module, not a
copy or a simulated scanner. It does not modify the KArchiver repository or
auto-enable the observer for any operation.

## Run

Use a local, trusted KArchiver checkout and Rust 1.101 or newer:

```sh
scripts/karchiver.sh ../KArchiver ca4c3dae058e0b6696e16533ad5a37178a3ecdc8
SPANVISOR_TEST_ARCHIVES=1 scripts/karchiver.sh ../KArchiver ca4c3dae058e0b6696e16533ad5a37178a3ecdc8
```

The first command requires only Rust and Git. The second uses the lab's locked
dependencies for real TAR.GZ and Deflate ZIP members. The script selects the
exact Scanner source from the requested Git commit into a temporary directory
and removes it afterwards. It never builds or opens an Android application.

The scanner tests compare each original read request and return size, search
results and stop positions with and without a Spanvisor observer, including
when the shared payload budget refuses capture. Generated
archive tests additionally compare the compressed source's final position.
For the 128 KiB text fixture, the first match stops after 20 decoded bytes in
both paths; a missing match consumes the primary search's complete member.
No additional reads are issued to satisfy a later ticket. This is not a
physical-device benchmark or a guarantee about an arbitrary decoder's
internal buffering.

## Use the adapter

[`spanvisor::CaptureReader`](../src/reader.rs) wraps an existing authorized `Read`.
For every call it delegates to the original reader exactly once using the
unchanged buffer. The primary reader's bytes, error, and return count are
unchanged. It then forwards successful chunks to the Spanvisor tap. A capture
failure drops the optional tap instead of failing, retrying, or extending the
primary search.

In an application integrating the library:

1. The trusted host chooses its authorized member and existing search cap.
   Construct a plan with `Goal::Prefix(min(member_size, existing_search_cap))`.
   Include the host's existing decoded-byte allowance in this cap as well.
   Validate member identity and extents, and issue only the views admitted by
   the host's current access policy.
2. Keep the primary decoder, cancellation checks, byte/ratio accounting,
   password handling, and archive safety policies unchanged. Wrap the
   existing limited reader with `CaptureReader::new(reader, plan, revision)`.
   Do not create a second decoder. On plan or request admission failure,
   continue the original operation without those optional views.
3. The scanner consumes the wrapper as a normal `Read`. Finish the optional
   capture only after the primary operation and its host checks succeeded.
   On cancellation, decode failure, or denied access, drop the adapter and
   all outstanding tickets. Call `finish_preview(current_revision)` only for
   a confirmed successful preview stop. An unexpected EOF before the
   declared prefix or a changed revision disables delivery.
4. The resulting `Delivery` contains only admitted, reached windows.
   A multi-window ticket is atomic: every window must have been reached.
   Parse or inspect the exact windows, optionally via
   `Delivery::process_parallel`. Treat content as untrusted even when
   integrity passes. The adapter never reports an integrity verdict for
   a preview; full archive verification uses its own host-controlled check,
   `Goal::Check`, and `finish_checked` only after that check passes.

For example, using the existing production `scan_reader` on a reader already
authorized by the host:

```rust,ignore
let mut observed = CaptureReader::new(reader, plan, source_revision);
let primary = content_search::scan_reader(&mut observed, query, false, search_cap);
// Real backend: also complete all existing cancellation, limit, and source checks.
let optional_views = match &primary {
    Ok(_) => observed.finish_preview(current_source_revision).ok(),
    Err(_) => None, // Drop the tap without delivering any content.
};
// Return the original primary result even if optional capture was rejected.
```

The sample is an integration starting point. KArchiver's TAR, ZIP, single-stream,
RAR and 7z paths do not all share one decoder loop. In production, apply the
adapter only at pull-based, already-authorized member readers where the host
has an accurate primary prefix. Push-based decoders need a separate host-owned
tap integration. Do not attach it to a privileged, bypassed or unchecked read
path. Android/JNI integration and physical-device behavior remain to be tested.
