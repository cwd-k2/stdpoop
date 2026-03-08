use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;

#[derive(Parser)]
#[command(about = "View stdpoop spool files")]
struct Opt {
    /// Path to a .poop.zst file, or a spool directory to list
    path: PathBuf,
}

fn cat_poop(path: &std::path::Path) -> Result<()> {
    let file =
        fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut decoder = zstd::Decoder::new(file)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut buf = [0u8; 8192];

    loop {
        let n = decoder.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
    }

    Ok(())
}

fn list_spool(dir: &std::path::Path) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|ext| ext == "zst")
        })
        .collect();

    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        println!("{}", entry.path().display());
    }

    Ok(())
}

fn run(opt: Opt) -> Result<()> {
    if opt.path.is_dir() {
        list_spool(&opt.path)
    } else {
        cat_poop(&opt.path)
    }
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopcat: {e:#}");
        std::process::exit(1);
    }
}
