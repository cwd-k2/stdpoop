use std::io::Write;
use std::process::{Command, Stdio};

/// Decompress a .poop.zst file and return its content as a String.
fn decompress(path: &std::path::Path) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut decoder = zstd::Decoder::new(file).unwrap();
    let mut content = String::new();
    std::io::Read::read_to_string(&mut decoder, &mut content).unwrap();
    content
}

/// Walk a directory tree and collect all .zst files.
fn find_zst_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    walk(dir, &mut files);
    files.sort();
    files
}

fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, files);
            } else if path.extension().is_some_and(|e| e == "zst") {
                files.push(path);
            }
        }
    }
}

#[test]
fn stdin_to_spool_roundtrip() {
    let dir = tempfile::tempdir().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--spool", dir.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start poopd");

    {
        let stdin = child.stdin.as_mut().unwrap();
        for i in 0..100 {
            writeln!(stdin, "test line {i}").unwrap();
        }
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "poopd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let files = find_zst_files(dir.path());
    assert!(!files.is_empty(), "no spool files created");

    let content = decompress(&files[0]);
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 100);
    assert_eq!(lines[0], "test line 0");
    assert_eq!(lines[99], "test line 99");
}

#[test]
fn tags_injected_on_write() {
    let dir = tempfile::tempdir().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--spool", dir.path().to_str().unwrap(), "--tags"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start poopd");

    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "#[svc=api,lv=trace] connection pool acquired").unwrap();
        writeln!(stdin, "untagged line here").unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());

    let files = find_zst_files(dir.path());
    let content = decompress(&files[0]);
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 2);

    assert!(lines[0].contains("svc=api"));
    assert!(lines[0].contains("lv=trace"));
    assert!(lines[0].contains("host="));
    assert!(lines[0].contains("pid="));
    assert!(lines[0].contains("ts="));

    assert!(lines[1].contains("host="));
    assert!(lines[1].contains("untagged line here"));
}

#[test]
fn spool_file_has_valid_zstd_frame() {
    // Verify that closing stdin produces a valid zstd file (finish() is called).
    // This is the same guarantee that the SIGTERM handler provides.
    let dir = tempfile::tempdir().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--spool", dir.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "frame integrity check").unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());

    let files = find_zst_files(dir.path());
    assert!(!files.is_empty());

    // If finish() wasn't called, this decompress would fail
    let content = decompress(&files[0]);
    assert_eq!(content.trim(), "frame integrity check");
}

#[test]
fn compression_level_validation() {
    let output = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--level", "0"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!output.status.success());

    let output = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--level", "23"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!output.status.success());
}
