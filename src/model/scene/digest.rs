use super::Scene;
use std::io;

/// 128-bit deterministic world-space content digest of a [`Scene`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneDigest(u64, u64);

/// Compact 32-byte fingerprint of a saved [`Scene`], replacing a duplicate
/// `Scene` clone in memory while preserving exact dirty-state semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneBaseline {
    render_generation: u32,
    mutation_version: u64,
    digest: SceneDigest,
}

impl SceneBaseline {
    pub fn capture(scene: &Scene) -> Self {
        Self {
            render_generation: scene.render_generation,
            mutation_version: scene.mutation_version,
            digest: scene.content_digest(),
        }
    }

    #[inline]
    pub fn is_clean(&self, scene: &Scene) -> bool {
        (self.render_generation == scene.render_generation
            && self.mutation_version == scene.mutation_version)
            || scene.content_digest() == self.digest
    }

    #[inline]
    pub fn is_dirty(&self, scene: &Scene) -> bool {
        !self.is_clean(scene)
    }
}

/// Zero-allocation streaming 128-bit writer hashing `Scene`'s existing
/// zero-clone world-space serialization independent of `write()` boundaries.
struct DigestWriter {
    h1: u64,
    h2: u64,
    rem: [u8; 8],
    rem_len: usize,
    total_len: u64,
}

impl DigestWriter {
    fn new() -> Self {
        Self {
            h1: 0x243f_6a88_85a3_08d3,
            h2: 0x1319_8a2e_0370_7344,
            rem: [0; 8],
            rem_len: 0,
            total_len: 0,
        }
    }

    #[inline]
    fn mix(&mut self, v: u64) {
        self.h1 = (self.h1 ^ v)
            .rotate_left(27)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.h2 = (self.h2 ^ v.wrapping_add(0xbf58_476d_1ce4_e5b9))
            .rotate_left(31)
            .wrapping_mul(0x94d0_49bb_1331_11eb);
    }

    fn finish(mut self) -> SceneDigest {
        if self.rem_len > 0 {
            self.rem[self.rem_len..].fill(0);
            self.mix(u64::from_le_bytes(self.rem));
        }
        self.mix(self.total_len);
        self.mix(0xff51_afd7_ed55_8ccd);
        SceneDigest(self.h1, self.h2)
    }
}

impl io::Write for DigestWriter {
    fn write(&mut self, mut buf: &[u8]) -> io::Result<usize> {
        let orig_len = buf.len();
        self.total_len = self.total_len.wrapping_add(orig_len as u64);
        if self.rem_len > 0 {
            let take = (8 - self.rem_len).min(buf.len());
            self.rem[self.rem_len..self.rem_len + take].copy_from_slice(&buf[..take]);
            self.rem_len += take;
            buf = &buf[take..];
            if self.rem_len == 8 {
                self.mix(u64::from_le_bytes(self.rem));
                self.rem_len = 0;
            }
        }
        let (chunks, tail) = buf.as_chunks::<8>();
        for &c in chunks {
            self.mix(u64::from_le_bytes(c));
        }
        if !tail.is_empty() {
            self.rem[..tail.len()].copy_from_slice(tail);
            self.rem_len = tail.len();
        }
        Ok(orig_len)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn compute_scene_digest(scene: &Scene) -> SceneDigest {
    let mut w = DigestWriter::new();
    let _ = serde_json::to_writer(&mut w, scene);
    w.finish()
}
