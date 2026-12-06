use super::Scene;
use serde::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant, Serializer,
};
use serde::Serialize;
use std::fmt;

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
        if self.render_generation == scene.render_generation
            && self.mutation_version == scene.mutation_version
        {
            return true;
        }
        scene.content_digest() == self.digest
    }

    #[inline]
    pub fn is_dirty(&self, scene: &Scene) -> bool {
        !self.is_clean(scene)
    }
}

#[derive(Debug)]
struct DigestError;
impl fmt::Display for DigestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("digest serialization failed")
    }
}
impl std::error::Error for DigestError {}
impl ser::Error for DigestError {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Self
    }
}

/// Zero-allocation 128-bit `serde::Serializer` that hashes `Scene`'s existing
/// zero-clone world-space serialization directly without formatting JSON.
struct DigestHasher {
    h1: u64,
    h2: u64,
}

impl DigestHasher {
    const K1: u64 = 0x9e37_79b9_7f4a_7c15;
    const K2: u64 = 0xbf58_476d_1ce4_e5b9;
    const K3: u64 = 0x94d0_49bb_1331_11eb;

    #[inline]
    fn new() -> Self {
        Self {
            h1: 0x243f_6a88_85a3_08d3,
            h2: 0x1319_8a2e_0370_7344,
        }
    }

    #[inline]
    fn mix(&mut self, v: u64) {
        self.h1 = (self.h1 ^ v).rotate_left(27).wrapping_mul(Self::K1);
        self.h2 = (self.h2 ^ v.wrapping_add(Self::K2))
            .rotate_left(31)
            .wrapping_mul(Self::K3);
    }

    #[inline]
    fn mix_bytes(&mut self, bytes: &[u8]) {
        self.mix(bytes.len() as u64);
        let (chunks, rem) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            self.mix(u64::from_le_bytes(chunk));
        }
        if !rem.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rem.len()].copy_from_slice(rem);
            self.mix(u64::from_le_bytes(tail));
        }
    }

    #[inline]
    fn finish(mut self) -> SceneDigest {
        self.mix(0xff51_afd7_ed55_8ccd);
        self.mix(0xc4ce_b9fe_1a85_ec53);
        SceneDigest(self.h1, self.h2)
    }
}

type Res = Result<(), DigestError>;

impl Serializer for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    #[inline]
    fn serialize_bool(self, v: bool) -> Res {
        self.mix(u64::from(v));
        Ok(())
    }
    #[inline]
    fn serialize_i8(self, v: i8) -> Res {
        self.mix(v as u64);
        Ok(())
    }
    #[inline]
    fn serialize_i16(self, v: i16) -> Res {
        self.mix(v as u64);
        Ok(())
    }
    #[inline]
    fn serialize_i32(self, v: i32) -> Res {
        self.mix(v as u64);
        Ok(())
    }
    #[inline]
    fn serialize_i64(self, v: i64) -> Res {
        self.mix(v as u64);
        Ok(())
    }
    #[inline]
    fn serialize_u8(self, v: u8) -> Res {
        self.mix(u64::from(v));
        Ok(())
    }
    #[inline]
    fn serialize_u16(self, v: u16) -> Res {
        self.mix(u64::from(v));
        Ok(())
    }
    #[inline]
    fn serialize_u32(self, v: u32) -> Res {
        self.mix(u64::from(v));
        Ok(())
    }
    #[inline]
    fn serialize_u64(self, v: u64) -> Res {
        self.mix(v);
        Ok(())
    }
    #[inline]
    fn serialize_f32(self, v: f32) -> Res {
        self.serialize_f64(f64::from(v))
    }
    #[inline]
    fn serialize_f64(self, v: f64) -> Res {
        let bits = if v == 0.0 {
            0
        } else if v.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            v.to_bits()
        };
        self.mix(bits);
        Ok(())
    }
    #[inline]
    fn serialize_char(self, v: char) -> Res {
        self.mix(u64::from(v as u32));
        Ok(())
    }
    #[inline]
    fn serialize_str(self, v: &str) -> Res {
        self.mix_bytes(v.as_bytes());
        Ok(())
    }
    #[inline]
    fn serialize_bytes(self, v: &[u8]) -> Res {
        self.mix_bytes(v);
        Ok(())
    }
    #[inline]
    fn serialize_none(self) -> Res {
        self.mix(0);
        Ok(())
    }
    #[inline]
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Res {
        self.mix(1);
        v.serialize(self)
    }
    #[inline]
    fn serialize_unit(self) -> Res {
        self.mix(2);
        Ok(())
    }
    #[inline]
    fn serialize_unit_struct(self, _: &'static str) -> Res {
        self.mix(3);
        Ok(())
    }
    #[inline]
    fn serialize_unit_variant(self, _: &'static str, idx: u32, _: &'static str) -> Res {
        self.mix(u64::from(idx) ^ 0x1000);
        Ok(())
    }
    #[inline]
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, v: &T) -> Res {
        v.serialize(self)
    }
    #[inline]
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        idx: u32,
        _: &'static str,
        v: &T,
    ) -> Res {
        self.mix(u64::from(idx) ^ 0x2000);
        v.serialize(self)
    }
    #[inline]
    fn serialize_seq(self, _: Option<usize>) -> Result<Self, DigestError> {
        self.mix(0x3001);
        Ok(self)
    }
    #[inline]
    fn serialize_tuple(self, _: usize) -> Result<Self, DigestError> {
        self.mix(0x3002);
        Ok(self)
    }
    #[inline]
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, DigestError> {
        self.mix(0x3003);
        Ok(self)
    }
    #[inline]
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        idx: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, DigestError> {
        self.mix(u64::from(idx) ^ 0x3004);
        Ok(self)
    }
    #[inline]
    fn serialize_map(self, _: Option<usize>) -> Result<Self, DigestError> {
        self.mix(0x3005);
        Ok(self)
    }
    #[inline]
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, DigestError> {
        self.mix(0x3006);
        Ok(self)
    }
    #[inline]
    fn serialize_struct_variant(
        self,
        _: &'static str,
        idx: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, DigestError> {
        self.mix(u64::from(idx) ^ 0x3007);
        Ok(self)
    }
}

impl SerializeSeq for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Res {
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4001);
        Ok(())
    }
}
impl SerializeTuple for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Res {
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4002);
        Ok(())
    }
}
impl SerializeTupleStruct for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Res {
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4003);
        Ok(())
    }
}
impl SerializeTupleVariant for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Res {
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4004);
        Ok(())
    }
}
impl SerializeMap for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> Res {
        k.serialize(&mut **self)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> Res {
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4005);
        Ok(())
    }
}
impl SerializeStruct for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, k: &'static str, v: &T) -> Res {
        self.mix_bytes(k.as_bytes());
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4006);
        Ok(())
    }
}
impl SerializeStructVariant for &mut DigestHasher {
    type Ok = ();
    type Error = DigestError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, k: &'static str, v: &T) -> Res {
        self.mix_bytes(k.as_bytes());
        v.serialize(&mut **self)
    }
    fn end(self) -> Res {
        self.mix(0x4007);
        Ok(())
    }
}

pub(super) fn compute_scene_digest(scene: &Scene) -> SceneDigest {
    let mut hasher = DigestHasher::new();
    let _ = scene.serialize(&mut hasher);
    hasher.finish()
}
