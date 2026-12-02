//! Step 6: join the part files in byte order into the final file (implementation-plan §3.1).

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::plan::{Range, UNKNOWN_END};

pub fn part_path(temp: &Path, idx: u32) -> PathBuf {
    temp.join(format!("part-{idx:02}"))
}

/// Parts are copied by start offset, `len()` bytes each: bytes a chunk wrote past a shrunk end are dropped.
/// Returns the final path (renamed "name (1).ext" if the name is taken).
pub fn merge(temp: &Path, chunks: &[Range], total: Option<u64>, dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let mut chunks = chunks.to_vec();
    chunks.sort_by_key(|c| c.start);
    let streamed = chunks.iter().any(|c| c.end == UNKNOWN_END);
    if !streamed {
        // parts must tile the file exactly, or the result would be corrupt
        let mut next = 0;
        for c in &chunks {
            if c.start != next {
                return Err(format!("Chunk table has a gap at byte {next}"));
            }
            next = c.end + 1;
        }
        if total.is_some_and(|t| t != next) {
            return Err("Chunk table does not cover the file".into());
        }
    }

    fs::create_dir_all(dir).map_err(|e| format!("Can't use folder {}: {e}", dir.display()))?;
    if let Some(total) = total {
        let free = fs4::available_space(dir).map_err(|e| format!("Can't read free space: {e}"))?;
        if free < total {
            return Err(format!("Not enough free space to merge: need {total} bytes, {free} free"));
        }
    }

    let tmp = dir.join(format!("{filename}.sdl-tmp"));
    let result = join_parts(temp, &chunks, &tmp).and_then(|size| match total {
        Some(t) if t != size => Err(format!("Merged size {size} does not match {t}")),
        _ => Ok(()),
    });
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let dest = unique_path(dir, filename);
    fs::rename(&tmp, &dest).map_err(|e| format!("Can't rename {}: {e}", tmp.display()))?;
    let _ = fs::remove_dir_all(temp);
    Ok(dest)
}

fn join_parts(temp: &Path, chunks: &[Range], tmp: &Path) -> Result<u64, String> {
    let io_err = |e: io::Error| format!("Merge failed: {e}");
    let mut out = BufWriter::with_capacity(1 << 20, File::create(tmp).map_err(io_err)?);
    let mut size = 0;
    for c in chunks {
        let part = File::open(part_path(temp, c.idx)).map_err(|e| format!("Missing part-{:02}: {e}", c.idx))?;
        let n = io::copy(&mut part.take(c.len()), &mut out).map_err(io_err)?;
        if c.end != UNKNOWN_END && n != c.len() {
            return Err(format!("part-{:02} is short: {n} of {} bytes", c.idx, c.len()));
        }
        size += n;
    }
    out.flush().map_err(io_err)?;
    Ok(size)
}

pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).expect("free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sdl-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn merges_by_start_and_drops_extra_bytes() {
        let root = scratch("merge");
        let temp = root.join("1.sdl");
        fs::create_dir_all(&temp).unwrap();
        // idx order != byte order (part-02 came from a re-split of part-00)
        fs::write(part_path(&temp, 0), b"ABC").unwrap();
        fs::write(part_path(&temp, 1), b"GHIJ").unwrap();
        fs::write(part_path(&temp, 2), b"DEFxx").unwrap(); // "xx" past its end
        let chunks = [
            Range { idx: 1, start: 6, end: 9 },
            Range { idx: 0, start: 0, end: 2 },
            Range { idx: 2, start: 3, end: 5 },
        ];
        let out = merge(&temp, &chunks, Some(10), &root, "f.bin").unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"ABCDEFGHIJ");
        assert!(!temp.exists(), "temp folder removed");

        // name taken -> "f (1).bin"; short part -> error, nothing left behind
        fs::create_dir_all(&temp).unwrap();
        fs::write(part_path(&temp, 0), b"AB").unwrap();
        let err = merge(&temp, &[Range { idx: 0, start: 0, end: 2 }], Some(3), &root, "f.bin").unwrap_err();
        assert!(err.contains("short"), "{err}");
        assert!(!root.join("f.bin.sdl-tmp").exists());
        fs::write(part_path(&temp, 0), b"ABC").unwrap();
        let out = merge(&temp, &[Range { idx: 0, start: 0, end: 2 }], Some(3), &root, "f.bin").unwrap();
        assert_eq!(out.file_name().unwrap(), "f (1).bin");

        // gap in the table is refused
        fs::create_dir_all(&temp).unwrap();
        assert!(merge(&temp, &[Range { idx: 0, start: 1, end: 2 }], Some(3), &root, "g.bin").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
