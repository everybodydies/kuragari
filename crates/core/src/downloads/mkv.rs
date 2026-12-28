//! Reads just enough of a Matroska file to tell whether a transcode was cut
//! short.

use super::*;

/// Whether a transcode that ends at `got` seconds stopped well short of a
/// `expected`-second runtime (runtimes are approximate, and the last
/// cluster starts a few seconds before the end).
pub(super) fn transcode_cut_short(got: f64, expected: f64) -> bool {
    got < expected * 0.95 - 10.0
}

/// How far into the video a Matroska file reaches: the timestamp of its
/// last cluster, read from the end of the file. `None` if it can't be read.
pub(super) async fn mkv_played_secs(path: &Path) -> Option<f64> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    const HEAD: u64 = 64 * 1024;
    const TAIL: u64 = 16 * 1024 * 1024;
    let mut f = tokio::fs::File::open(path).await.ok()?;
    let len = f.metadata().await.ok()?.len();
    let mut head = vec![0u8; usize::try_from(len.min(HEAD)).ok()?];
    f.read_exact(&mut head).await.ok()?;
    let start = len.saturating_sub(TAIL);
    f.seek(std::io::SeekFrom::Start(start)).await.ok()?;
    let mut tail = Vec::with_capacity(usize::try_from(len - start).ok()?);
    f.read_to_end(&mut tail).await.ok()?;
    match mkv_last_cluster_secs(&head, &tail) {
        // A whole file that is Matroska with no cluster holds no video yet.
        None if start == 0 && head.starts_with(&MKV_MAGIC) => Some(0.0),
        r => r,
    }
}

/// The EBML header id every Matroska file starts with.
const MKV_MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];

/// EBML variable-length number at the start of `b`: (value, bytes used).
/// An all-ones value (unknown size) comes back as `u64::MAX`.
fn ebml_vint(b: &[u8]) -> Option<(u64, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || b.len() < len {
        return None;
    }
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let mut v = u64::from(first & mask);
    let mut all_ones = (first & mask) == mask;
    for &x in &b[1..len] {
        v = (v << 8) | u64::from(x);
        all_ones &= x == 0xFF;
    }
    Some((if all_ones { u64::MAX } else { v }, len))
}

/// Unsigned EBML element value at `b` (after its id): size, then 1 to 8
/// bytes big-endian.
fn ebml_uint(b: &[u8]) -> Option<u64> {
    let (size, used) = ebml_vint(b)?;
    let size = usize::try_from(size).ok().filter(|s| (1..=8).contains(s))?;
    let bytes = b.get(used..used + size)?;
    Some(bytes.iter().fold(0u64, |v, x| (v << 8) | u64::from(*x)))
}

/// The latest cluster timestamp in seconds. `head` is the start of the
/// file (for the TimecodeScale), `tail` its end. A cluster is the id
/// 1F 43 B6 75 and a size, then its Timecode (E7), which ffmpeg puts
/// after a CRC-32 (BF) and other muxers may put after a Void (EC).
pub(super) fn mkv_last_cluster_secs(head: &[u8], tail: &[u8]) -> Option<f64> {
    const CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];
    const TIMECODE_SCALE: [u8; 3] = [0x2A, 0xD7, 0xB1];
    if !head.starts_with(&MKV_MAGIC) {
        return None;
    }
    let scale_ns = head
        .windows(3)
        .position(|w| w == TIMECODE_SCALE)
        .and_then(|i| ebml_uint(&head[i + 3..]))
        .filter(|s| *s > 0)
        .unwrap_or(1_000_000);
    // The highest of all clusters found: the bytes `1F 43 B6 75 .. E7` can
    // also turn up inside frame data, and a stray low value must not make a
    // complete file look cut short (a stray high one only misses a cut).
    let timecode = (0..tail.len().saturating_sub(3)).filter_map(|i| {
        if tail[i..i + 4] != CLUSTER {
            return None;
        }
        let rest = &tail[i + 4..];
        let (_, used) = ebml_vint(rest)?;
        let mut rest = rest.get(used..)?;
        // Skip at most a CRC-32 and a Void before the Timecode.
        for _ in 0..2 {
            match rest.first() {
                Some(0xBF | 0xEC) => {
                    let (size, n) = ebml_vint(&rest[1..])?;
                    let skip = 1 + n + usize::try_from(size).ok().filter(|s| *s <= 64)?;
                    rest = rest.get(skip..)?;
                }
                _ => break,
            }
        }
        if rest.first() != Some(&0xE7) {
            return None;
        }
        ebml_uint(&rest[1..])
    })
    .max()?;
    Some(timecode as f64 * scale_ns as f64 / 1e9)
}
