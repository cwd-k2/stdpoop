use std::io::Write;
use std::process::{Command, Stdio};

/// Decompress a .poop.zst file and return its content as a String.
fn decompress(path: &std::path::Path) -> String {
    decompress_with_dict(path, None)
}

fn decompress_with_dict(path: &std::path::Path, dict: Option<&[u8]>) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut decoder = if let Some(d) = dict {
        zstd::Decoder::with_dictionary(std::io::BufReader::new(file), d).unwrap()
    } else {
        zstd::Decoder::new(file).unwrap()
    };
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
fn dictionary_compression_roundtrip() {
    let spool1 = tempfile::tempdir().unwrap();

    // Step 1: Create spool files without dictionary (training data)
    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args(["--spool", spool1.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let stdin = child.stdin.as_mut().unwrap();
        for i in 0..200 {
            writeln!(stdin, "2026-03-08T12:00:00Z INFO service=api request_id={i:08x} handler=/api/v1/users status=200 latency=42ms").unwrap();
        }
    }
    child.wait().unwrap();

    let training_files = find_zst_files(spool1.path());
    assert!(!training_files.is_empty());

    // Step 2: Train dictionary from the spool data
    let training_data = decompress(&training_files[0]);
    let samples: Vec<&[u8]> = training_data.lines().map(|l| l.as_bytes()).collect();
    let dict = zstd::dict::from_samples(&samples, 65536).unwrap();

    let dict_path = spool1.path().join("dict.zstd");
    std::fs::write(&dict_path, &dict).unwrap();

    // Step 3: Compress new data WITH dictionary
    let spool2 = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args([
            "--spool",
            spool2.path().to_str().unwrap(),
            "--dict",
            dict_path.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let stdin = child.stdin.as_mut().unwrap();
        for i in 0..50 {
            writeln!(stdin, "2026-03-08T13:00:00Z INFO service=api request_id={i:08x} handler=/api/v1/users status=200 latency=42ms").unwrap();
        }
    }
    child.wait().unwrap();

    let dict_files = find_zst_files(spool2.path());
    assert!(!dict_files.is_empty());

    // Step 4: Decompress WITH dictionary
    let content = decompress_with_dict(&dict_files[0], Some(&dict));
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 50);
    assert!(lines[0].contains("request_id=00000000"));
}

#[test]
fn rotation_creates_multiple_files() {
    let dir = tempfile::tempdir().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args([
            "--spool",
            dir.path().to_str().unwrap(),
            "--rotate-mb",
            "0", // rotate_bytes = 0 → rotate after every line
            "--rotate-sec",
            "9999",
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start poopd");

    let line_count = 10;
    {
        let stdin = child.stdin.as_mut().unwrap();
        for i in 0..line_count {
            writeln!(stdin, "rotation test line {i}").unwrap();
        }
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "poopd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let files = find_zst_files(dir.path());
    // With rotate-mb=0, every line triggers rotation → multiple files
    assert!(
        files.len() > 1,
        "expected multiple spool files, got {}",
        files.len()
    );

    // Verify all lines are recoverable across all files
    let mut all_lines: Vec<String> = Vec::new();
    for f in &files {
        let content = decompress(f);
        all_lines.extend(content.lines().map(String::from));
    }
    assert_eq!(
        all_lines.len(),
        line_count,
        "expected {line_count} lines across {} files, got {}",
        files.len(),
        all_lines.len()
    );
}

#[test]
fn redaction_with_invalid_pattern_still_works() {
    // Config with one bad regex and one good one — only the good one should apply
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("test.toml");
    std::fs::write(
        &config_path,
        r#"
[[redact.rules]]
pattern = "[invalid"
replacement = "[BAD]"

[[redact.rules]]
pattern = "secret_\\w+"
replacement = "[REDACTED]"
"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_poopd"))
        .args([
            "--spool",
            dir.path().to_str().unwrap(),
            "--config",
            config_path.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start poopd");

    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "key=secret_abc123 other=hello").unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());

    // Verify stderr contains the skipped pattern warning
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("skipping invalid redaction pattern"),
        "expected warning about invalid pattern in stderr: {stderr}"
    );

    // Verify the good rule was applied
    let files = find_zst_files(dir.path());
    assert!(!files.is_empty());
    let content = decompress(&files[0]);
    assert!(
        content.contains("[REDACTED]"),
        "good redaction rule should still apply: {content}"
    );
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
