# Security and resource model

Spanvisor is a component of a trusted in-process host. It is not a process sandbox, security boundary between mutually hostile native code, archive parser, signature verifier, extraction path policy, or substitute for application permission checks.

## Invariants

- The primary read extent is fixed before requests; optional ranges cannot request more decoder work or stronger host verification. The optional `CaptureReader` adapter delegates already-requested reads and never initiates a read on its own.
- A grant carries a private pass identity. Windows may only be derived inside the granted member-relative interval. Tickets may only be redeemed against their own delivery and are not cloneable.
- Member extents cannot overlap or escape the declared stream. Admission is all-or-nothing; a dropped ticket does not restore the admission budget.
- Offsets are half-open. Capture accepts contiguous chunks from zero; a wrong generation, offset or overflow aborts the pass. Never use an errored tap to publish data.
- Integrity is host-attested, not independently checked by Spanvisor. Preview requires explicit host policy. Checked delivery is conditional on a complete check. Corruption checks do not authenticate adversarial content.
- The private backing buffer stores the union of admitted windows; each returned view covers only its ticket's authorized range. Cross IPC or service boundaries with a copy of only the authorized bytes or derived metadata.

## Resource limits

The decoded, retained, disclosed, window and member caps constrain different resources. A shared `CaptureBudget` also bounds the sum of opted-in planned capture payload allocations across concurrent passes, retaining the charge until the buffer is dropped, including early previews. It is not a process-wide allocator or automatic limit for passes that do not opt in. The host must additionally limit compressed input, decompression memory, operation time, number of parallel passes, callback memory, queue creation, application-level caches and per-client quotas. The library does not erase data already copied by a recipient or revoke an already delivered view. Decoder buffers, allocator overhead, plan metadata and recipient-owned results are outside the retained-byte counter. Handle errors explicitly and do not relax limits merely to satisfy an optional consumer.

No unsafe code is permitted in the core. This property does not establish freedom from all bugs or denial-of-service hazards. Report a suspected vulnerability privately using the repository's security reporting mechanism, and omit credentials, proprietary archives and unrelated personal data from the report.
