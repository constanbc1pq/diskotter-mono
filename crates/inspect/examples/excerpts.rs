//! Lab helper. Read one generated 4 MiB input from stdin and send framed excerpts to the scorer.
use std::io::{Read, Write};
fn main() -> std::io::Result<()> {
    let mut raw = vec![];
    std::io::stdin().take((4 << 20) + 1).read_to_end(&mut raw)?;
    assert_eq!(raw.len(), 4 << 20);
    let (_, clips, _) = diskotter_inspect::fragments::search(&raw, || true);
    let mut out = std::io::stdout().lock();
    for c in clips {
        for n in [c.first, c.count, c.track_samples as usize, c.data.len()] {
            out.write_all(&(n as u64).to_le_bytes())?;
        }
        out.write_all(&c.data)?;
    }
    Ok(())
}
