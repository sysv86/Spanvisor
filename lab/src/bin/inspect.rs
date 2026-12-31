//! cargo run -p spanvisor-lab --bin inspect -- [file.zip INDEX]
use spanvisor_lab::{Result, demo, zip_member};
use std::io::Read;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {
            for prefix in [Some(576), Some(20_224), None] {
                println!(
                    "Primary prefix {prefix:?}\n{:#?}",
                    demo(prefix, 4096, false)?
                );
            }
        }
        [path, ordinal] => {
            let ordinal = ordinal
                .to_str()
                .ok_or("expected a numeric index")?
                .parse()?;
            let file = std::fs::File::open(path)?;
            if !file.metadata()?.is_file() {
                return Err("expected a regular file".into());
            }
            let mut snapshot = Vec::new();
            file.take((8 << 20) + 1).read_to_end(&mut snapshot)?;
            println!("{:#?}", zip_member(&snapshot, ordinal)?);
        }
        _ => return Err("usage: inspect [file.zip INDEX]".into()),
    }
    Ok(())
}
