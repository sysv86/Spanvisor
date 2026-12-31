//! Small scalar-only WebAssembly interface for the built-in, fixed fixture.
//! No host pointers, user-supplied data, archive bytes or raw slices cross it.
use spanvisor_lab::demo;
use std::cell::RefCell;

thread_local! { static RESULT: RefCell<String> = const { RefCell::new(String::new()) }; }

// SAFETY: standalone cdylib owns the two uniquely prefixed export names.
// All arguments are integers, with no pointers or external symbol imports.
#[unsafe(no_mangle)]
pub extern "C" fn spanvisor_demo(end: u32, cap: u32, mode: u32) -> u32 {
    let prefix = (mode == 0).then_some(end as u64);
    let response = match demo(prefix, cap as usize, mode == 2) {
        Ok(r) => {
            let kind = r
                .kind
                .map(str::to_owned)
                .unwrap_or_else(|e| format!("{e:?}"));
            let size = r
                .size
                .map(|s| s.map_or_else(|| "?".into(), |(w, h)| format!("{w} × {h}")))
                .unwrap_or_else(|e| format!("{e:?}"));
            let charset = r
                .charset
                .map(|v| v.unwrap_or("?").to_string())
                .unwrap_or_else(|e| format!("{e:?}"));
            let ends = r
                .ends
                .map(|v| v.to_string())
                .unwrap_or_else(|e| format!("{e:?}"));
            format!(
                "{}|{}|{}|{}|{}|{}|{}|{}|{}|{:?}",
                r.cost.decoded,
                r.cost.retained,
                r.cost.disclosed,
                r.calls,
                r.cost.regions,
                kind,
                size,
                charset,
                ends,
                r.verdict
            )
        }
        Err(_) => "failed".to_owned(),
    };
    let len = response.len() as u32;
    RESULT.with(|s| s.replace(response));
    len
}

// SAFETY: the only export with this name. Bounds-checked integer interface.
#[unsafe(no_mangle)]
pub extern "C" fn spanvisor_result_byte(index: u32) -> u32 {
    RESULT.with(|s| {
        s.borrow()
            .as_bytes()
            .get(index as usize)
            .copied()
            .unwrap_or_default() as u32
    })
}

// SAFETY: standalone module owns this uniquely prefixed scalar export.
#[unsafe(no_mangle)]
pub extern "C" fn spanvisor_contract_probe() -> u32 {
    u32::from(spanvisor_lab::portability_contract().unwrap_or(false))
}
